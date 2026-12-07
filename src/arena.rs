//! Self-play harness and procedural-map evaluation pipeline.
//!
//! PRD refs: 004 §3–§8 (E7–E18), 003 §8 (A28–A29).
//!
//! Measurement contract (PLAN Phase X1):
//! - games are played in blocks of `num_players` that share one tile-bag seed
//!   and force every possible starter exactly once (common random numbers);
//! - fairness is reported by turn-order offset from the starter, never by
//!   absolute seat — seat 0 is not necessarily the starter;
//! - the measuring agent is the shipped `az` agent with hidden hands on by
//!   default; see `hide_hands` in `AzConfig`.

use crate::az::AzAgent;
use crate::game::{Action, Player, Rng, TnEGame};
use crate::maps::{MapGeometry, MapSpec};
use crate::puct::{Puct, PuctConfig};
use crate::solver::{EngineEvaluator, EngineWeights, Evaluator, TigrisAndEuphrates};
use minimax::{Game, IterativeOptions, IterativeSearch, Negamax, Strategy};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Statistical gate for map fairness (PRD 004 §5, E11–E12).
///
/// A map is rejected only when there is enough evidence that a seat's win rate
/// lies outside the equivalence band `1/np ± margin` (95% Wilson CI disjoint
/// from the band), or when cross-budget results are unstable.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    /// Practical-equivalence half-width, in absolute win-rate units.
    /// `0.08` = ±8 percentage points around `1/np`.
    pub margin: f64,
    /// Minimum games before fairness gating applies.
    pub min_games: u32,
    /// Max allowed |Δfairness| between search budgets before rejecting.
    pub budget_tolerance: f64,
}

impl Default for Gate {
    fn default() -> Self {
        Gate {
            margin: 0.08,
            min_games: 40,
            budget_tolerance: 0.15,
        }
    }
}

/// One completed game.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameRecord {
    pub num_players: u8,
    pub winner_seat: Option<usize>,
    pub scores: [u8; 4],
    pub treasures: [u8; 4],
    pub raw_points: [[u32; 4]; 4],
    pub moves: u32,
    pub conflicts: u32,
    pub monuments: u32,
    pub start_seat: usize,
    pub opening: Vec<u32>,
    pub finish_margin: i32,
    pub hit_cap: bool,
    /// Seat leading at 25%, 50% and 75% of the game (-1 = none/tie).
    pub leader_samples: [i8; 3],
    /// Bucketed winning profile: `4·bottleneck_colour + min(treasures, 3)`.
    pub winner_profile: u8,
}

/// Build the strategy object for one seat.
fn seat_agent(agent: &Agent4p, seed: u64) -> Box<dyn Strategy<TigrisAndEuphrates>> {
    match agent {
        Agent4p::Puct(c) => Box::new(Puct::new(*c, seed)) as Box<dyn Strategy<TigrisAndEuphrates>>,
        Agent4p::Az { cfg, net } => Box::new(AzAgent::new(
            *cfg,
            net.as_ref().map(|n| (**n).clone()),
            seed,
        )) as Box<dyn Strategy<TigrisAndEuphrates>>,
        Agent4p::Random => Box::new(minimax::Random::<TigrisAndEuphrates>::with_seed(seed)),
    }
}

/// Play one complete game on `map` with one agent per seat.
///
/// Agents get per-game, per-seat random search seeds so a fixed seat never has
/// a systematic RNG advantage. `forced_start` overrides the seed-chosen
/// starter; this is what makes seat blocks comparable (same bag, different
/// starter).
pub fn play_game(
    map: &MapSpec,
    agents: &[Agent4p],
    num_players: u8,
    seed: u64,
    max_moves: u32,
    forced_start: Option<Player>,
    finish_round: bool,
) -> GameRecord {
    let mut game = match forced_start {
        Some(p) => map.start_game_start(num_players, seed, p),
        None => map.start_game(num_players, seed),
    };
    game.finish_round = finish_round;

    let mut srng = Rng::new(seed ^ 0xDEAD_BEEF_CAFE_F00D);
    let agent_seeds: Vec<u64> = (0..num_players).map(|_| srng.next_u64()).collect();
    let mut seats: Vec<Box<dyn Strategy<TigrisAndEuphrates>>> = (0..num_players as usize)
        .map(|s| seat_agent(&agents[s % agents.len()], agent_seeds[s]))
        .collect();

    let start_seat = game.next_player().index().unwrap_or(0);
    let mut moves = 0u32;
    let mut conflicts = 0u32;
    let mut monuments = 0u32;
    let mut opening: Vec<u32> = Vec::new();
    let mut leader_trace: Vec<i8> = Vec::new();

    while !game.state.is_empty() && moves < max_moves {
        let seat = match game.next_player().index() {
            Some(s) => s,
            None => break,
        };
        let Some(action) = seats[seat].choose_move(&game) else {
            break;
        };

        if opening.len() < num_players as usize * 2 {
            opening.push(crate::eval::Factor::from(&action).key());
        }

        let had_conflict = game.internal_conflict.is_some() || game.external_conflict.is_some();
        match TigrisAndEuphrates::apply(&mut game, action) {
            Some(next) => game = next,
            None => break,
        }
        if !had_conflict && (game.internal_conflict.is_some() || game.external_conflict.is_some()) {
            conflicts += 1;
        }
        if matches!(action, Action::BuildMonument(_)) {
            monuments += 1;
        }
        moves += 1;
        leader_trace.push(
            game.standings()
                .first()
                .and_then(|(p, _)| p.index())
                .map(|s| s as i8)
                .unwrap_or(-1),
        );
    }

    let leader_samples = [0.25, 0.5, 0.75].map(|f| {
        if leader_trace.is_empty() {
            -1
        } else {
            let i = ((leader_trace.len() as f64 * f) as usize).min(leader_trace.len() - 1);
            leader_trace[i]
        }
    });

    let hit_cap = moves >= max_moves && !game.state.is_empty();
    finalize(
        &game,
        start_seat,
        moves,
        conflicts,
        monuments,
        opening,
        hit_cap,
        leader_samples,
    )
}

fn finalize(
    game: &TnEGame,
    start_seat: usize,
    moves: u32,
    conflicts: u32,
    monuments: u32,
    opening: Vec<u32>,
    hit_cap: bool,
    leader_samples: [i8; 3],
) -> GameRecord {
    let np = game.num_players as usize;
    let mut scores = [0u8; 4];
    let mut treasures = [0u8; 4];
    let mut raw_points = [[0u32; 4]; 4];
    for i in 0..np {
        let ps = &game.players.0[i];
        scores[i] = ps.calculate_score();
        treasures[i] = ps.score_treasure;
        raw_points[i] = [
            ps.score_red as u32,
            ps.score_blue as u32,
            ps.score_green as u32,
            ps.score_black as u32,
        ];
    }
    let standings = game.standings();
    let winner_seat = if hit_cap {
        // A game cut off at `max_moves` has no winner; counting its current
        // standings as a win biases every metric that uses win rate.
        None
    } else if game.num_players == 2 {
        // `standings()` always has a first element because it breaks ties by
        // seat index. Two-player games call an equal score a draw (R13.3).
        game.winner().index()
    } else {
        standings.first().and_then(|(p, _)| p.index())
    };
    let best = standings.first().map(|(_, s)| *s as i32).unwrap_or(0);
    let second = standings.get(1).map(|(_, s)| *s as i32).unwrap_or(best);

    // The colour that decided the winner's score (they are scored on their
    // weakest colour) is the most compact description of how they won.
    let wi = winner_seat.unwrap_or(0).min(3);
    let rp = raw_points[wi];
    let bottleneck = (0..4).min_by_key(|c| rp[*c]).unwrap_or(0) as u8;
    let winner_profile = bottleneck * 4 + treasures[wi].min(3);

    GameRecord {
        num_players: game.num_players,
        winner_seat,
        scores,
        treasures,
        raw_points,
        moves,
        conflicts,
        monuments,
        start_seat,
        opening,
        finish_margin: best - second,
        hit_cap,
        leader_samples,
        winner_profile,
    }
}

/// Aggregate metrics for one map (PRD 004 §4).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metrics {
    pub games: u32,
    pub num_players: u8,
    /// Absolute seat (diagnostic only; seat 0 is not necessarily the starter).
    pub win_rate_by_seat: [f64; 4],
    pub win_ci_low: [f64; 4],
    pub win_ci_high: [f64; 4],
    /// Turn-order offset from the starter: index 0 is the starter. This is the
    /// fairness signal that actually means something.
    pub win_rate_by_order: [f64; 4],
    pub order_ci_low: [f64; 4],
    pub order_ci_high: [f64; 4],
    pub avg_score_by_seat: [f64; 4],
    pub score_ci_low: [f64; 4],
    pub score_ci_high: [f64; 4],
    /// Mean final score minus the mean of the other seats, by order offset.
    pub avg_margin_by_order: [f64; 4],
    pub score_spread: f64,
    pub starter_win_rate: f64,
    pub starter_advantage: f64,
    pub avg_moves: f64,
    pub cap_rate: f64,
    pub conflict_rate: f64,
    pub monument_rate: f64,
    pub runaway_rate: f64,
    /// Shannon entropy of the first `2·np` actions, in bits.
    pub opening_entropy_bits: f64,
    pub distinct_openings: u32,
    /// Normalised entropy (0..1) over winning profiles.
    pub strategy_entropy: f64,
    pub lead_change_rate: f64,
    pub comeback_rate: f64,
    pub seat_chi2: f64,
    pub order_chi2: f64,
    pub fairness_score: f64,
    pub quality_score: f64,
    pub total_score: f64,
    pub gate_games_ok: bool,
    pub rejected: bool,
    pub reject_reason: Option<String>,
}

/// Wilson score interval for a binomial proportion.
fn wilson(successes: f64, n: f64, z: f64) -> (f64, f64) {
    if n <= 0.0 {
        return (0.0, 0.0);
    }
    let p = successes / n;
    let denom = 1.0 + z * z / n;
    let centre = p + z * z / (2.0 * n);
    let margin = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt();
    ((centre - margin) / denom, (centre + margin) / denom)
}

/// Percentile bootstrap CI for a mean (E12).
fn bootstrap_mean_ci(values: &[f64], iters: u32, seed: u64) -> (f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    let n = values.len();
    let mut rng = Rng::new(seed);
    let mut means = Vec::with_capacity(iters as usize);
    for _ in 0..iters {
        let mut s = 0.0;
        for _ in 0..n {
            s += values[rng.below(n as u64) as usize];
        }
        means.push(s / n as f64);
    }
    means.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let lo_idx = ((iters as f64 * 0.025) as usize).min(iters as usize - 1);
    let hi_idx = ((iters as f64 * 0.975) as usize).min(iters as usize - 1);
    (means[lo_idx], means[hi_idx])
}

/// Shannon entropy in bits (no artificial normalisation).
fn entropy_bits(counts: &[u32]) -> f64 {
    let total: u32 = counts.iter().sum();
    if total == 0 {
        return 0.0;
    }
    let mut h = 0.0;
    for &c in counts {
        if c > 0 {
            let p = c as f64 / total as f64;
            h -= p * p.log2();
        }
    }
    h
}

pub fn compute_metrics(records: &[GameRecord], num_players: u8) -> Metrics {
    compute_metrics_with(records, num_players, Gate::default())
}

pub fn compute_metrics_with(records: &[GameRecord], num_players: u8, gate: Gate) -> Metrics {
    let n = records.len() as f64;
    let np = num_players as usize;
    let mut seat_wins = [0u32; 4];
    let mut order_wins = [0u32; 4];
    let mut seat_score_sum = [0f64; 4];
    let mut order_margin_sum = [0f64; 4];
    let mut seat_scores: [Vec<f64>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut total_moves = 0u32;
    let mut cap_hits = 0u32;
    let mut total_conflicts = 0u32;
    let mut total_monuments = 0u32;
    let mut opening_counts: std::collections::HashMap<Vec<u32>, u32> =
        std::collections::HashMap::new();
    let mut profile_counts = [0u32; 16];
    let mut lead_changes = 0u32;
    let mut comebacks = 0u32;
    let mut runaways = 0u32;
    let mut spread_sum = 0f64;

    for r in records {
        let start = r.start_seat % np;
        if let Some(w) = r.winner_seat {
            if w < 4 {
                seat_wins[w] += 1;
                let order = (w + np - start) % np;
                order_wins[order] += 1;
            }
        }
        let total: f64 = (0..np).map(|i| r.scores[i] as f64).sum();
        let mean = total / np as f64;
        for i in 0..np {
            seat_score_sum[i] += r.scores[i] as f64;
            seat_scores[i].push(r.scores[i] as f64);
            let order = (i + np - start) % np;
            order_margin_sum[order] += r.scores[i] as f64 - mean;
        }
        let hi = (0..np).map(|i| r.scores[i]).max().unwrap_or(0) as f64;
        let lo = (0..np).map(|i| r.scores[i]).min().unwrap_or(0) as f64;
        spread_sum += hi - lo;

        total_moves += r.moves;
        if r.hit_cap {
            cap_hits += 1;
        }
        total_conflicts += r.conflicts;
        total_monuments += r.monuments;
        *opening_counts.entry(r.opening.clone()).or_insert(0) += 1;
        profile_counts[(r.winner_profile as usize).min(15)] += 1;
        if r.finish_margin >= 4 {
            runaways += 1;
        }

        // Leader trajectory: did the lead change, and did the winner have to
        // come from behind?
        let winner = r.winner_seat.map(|s| s as i8).unwrap_or(-1);
        let mut seq: Vec<i8> = r.leader_samples.to_vec();
        seq.push(winner);
        let changes = seq
            .windows(2)
            .filter(|w| w[0] >= 0 && w[1] >= 0 && w[0] != w[1])
            .count();
        if changes > 0 {
            lead_changes += 1;
        }
        if r.leader_samples[1] >= 0 && r.leader_samples[1] != winner {
            comebacks += 1;
        }
    }

    let mut win_rate = [0f64; 4];
    let mut win_ci_low = [0f64; 4];
    let mut win_ci_high = [0f64; 4];
    let mut order_rate = [0f64; 4];
    let mut order_ci_low = [0f64; 4];
    let mut order_ci_high = [0f64; 4];
    let mut avg_score = [0f64; 4];
    let mut score_ci_low = [0f64; 4];
    let mut score_ci_high = [0f64; 4];
    let mut avg_margin = [0f64; 4];
    for i in 0..np {
        win_rate[i] = seat_wins[i] as f64 / n.max(1.0);
        let (lo, hi) = wilson(seat_wins[i] as f64, n, 1.96);
        win_ci_low[i] = lo;
        win_ci_high[i] = hi;

        order_rate[i] = order_wins[i] as f64 / n.max(1.0);
        let (olo, ohi) = wilson(order_wins[i] as f64, n, 1.96);
        order_ci_low[i] = olo;
        order_ci_high[i] = ohi;

        avg_score[i] = seat_score_sum[i] / n.max(1.0);
        let (slo, shi) = bootstrap_mean_ci(&seat_scores[i], 500, 0xB007 ^ (i as u64));
        score_ci_low[i] = slo;
        score_ci_high[i] = shi;

        avg_margin[i] = order_margin_sum[i] / n.max(1.0);
    }

    let expected = 1.0 / np.max(1) as f64;
    let max_dev = (0..np)
        .map(|i| (order_rate[i] - expected).abs())
        .fold(0.0f64, f64::max);
    let fairness = (1.0 - max_dev / (1.0 - expected).max(1e-9)).clamp(0.0, 1.0);

    let chi2: f64 = (0..np)
        .map(|i| {
            let o = seat_wins[i] as f64;
            let e = n * expected;
            if e > 0.0 {
                (o - e).powi(2) / e
            } else {
                0.0
            }
        })
        .sum();
    let order_chi2: f64 = (0..np)
        .map(|i| {
            let o = order_wins[i] as f64;
            let e = n * expected;
            if e > 0.0 {
                (o - e).powi(2) / e
            } else {
                0.0
            }
        })
        .sum();

    let starter_win_rate = order_wins[0] as f64 / n.max(1.0);
    let starter_advantage = starter_win_rate - expected;

    let conflict_rate = if n > 0.0 {
        total_conflicts as f64 / n
    } else {
        0.0
    };
    let monument_rate = if n > 0.0 {
        total_monuments as f64 / n
    } else {
        0.0
    };
    let runaway_rate = runaways as f64 / n.max(1.0);
    let cap_rate = cap_hits as f64 / n.max(1.0);
    let distinct_openings = opening_counts.len() as u32;
    let opening_entropy_bits = entropy_bits(&opening_counts.values().copied().collect::<Vec<_>>());
    let strategy_entropy = (entropy_bits(&profile_counts) / 4.0).min(1.0);

    let interaction = 1.0 - (-conflict_rate / 2.0).exp();
    let build = monument_rate.min(1.0);
    let lead_change_rate = lead_changes as f64 / n.max(1.0);
    let comeback_rate = comebacks as f64 / n.max(1.0);
    let drama = (0.5 * lead_change_rate + 0.5 * comeback_rate).min(1.0);
    let close = 1.0 - runaway_rate;
    let quality =
        (0.25 * interaction + 0.15 * build + 0.20 * drama + 0.20 * close + 0.20 * strategy_entropy)
            .clamp(0.0, 1.0);

    let total_score = 0.6 * fairness + 0.4 * quality;

    // Statistical gate (E11–E12): reject only with enough evidence.
    let gate_games_ok = records.len() as u32 >= gate.min_games;
    let band_lo = expected - gate.margin;
    let band_hi = expected + gate.margin;
    let seat_outside = (0..np).any(|i| order_ci_high[i] < band_lo || order_ci_low[i] > band_hi);
    let rejected = gate_games_ok && seat_outside;
    let reject_reason = if rejected {
        let worst = (0..np)
            .max_by(|&a, &b| {
                (order_rate[a] - expected)
                    .abs()
                    .partial_cmp(&(order_rate[b] - expected).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(0);
        Some(format!(
            "turn-order {} win rate {:.2} outside {:.2}–{:.2} (95% CI [{:.2},{:.2}])",
            worst, order_rate[worst], band_lo, band_hi, order_ci_low[worst], order_ci_high[worst]
        ))
    } else {
        None
    };

    Metrics {
        games: records.len() as u32,
        num_players,
        win_rate_by_seat: win_rate,
        win_ci_low,
        win_ci_high,
        win_rate_by_order: order_rate,
        order_ci_low,
        order_ci_high,
        avg_score_by_seat: avg_score,
        score_ci_low,
        score_ci_high,
        avg_margin_by_order: avg_margin,
        score_spread: spread_sum / n.max(1.0),
        starter_win_rate,
        starter_advantage,
        avg_moves: total_moves as f64 / n.max(1.0),
        cap_rate,
        conflict_rate,
        monument_rate,
        runaway_rate,
        opening_entropy_bits,
        distinct_openings,
        strategy_entropy,
        lead_change_rate,
        comeback_rate,
        seat_chi2: chi2,
        order_chi2,
        fairness_score: fairness,
        quality_score: quality,
        total_score,
        gate_games_ok,
        rejected,
        reject_reason,
    }
}

/// One evaluated map in the final report.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapReport {
    pub name: String,
    pub map: MapSpec,
    pub geometry: MapGeometry,
    pub metrics: Metrics,
    #[serde(default)]
    pub games_detail: Vec<GameRecord>,
}

/// Run `games` self-play games on one map.
///
/// Games come in blocks of `num_players`: one tile-bag seed per block, the
/// starter forced to every offset once, and agent configs rotated by the same
/// offset (E8). Identical bags across a block mean the only difference between
/// the `np` games is who starts — exactly what the fairness gate needs.
pub fn evaluate_map(
    map: &MapSpec,
    agents: &[Agent4p],
    num_players: u8,
    games: u32,
    seed: u64,
    max_moves: u32,
    seat_blocks: bool,
    finish_round: bool,
) -> Vec<GameRecord> {
    let n = games as usize;
    let np = num_players as usize;
    let nthreads = worker_threads(games);
    let chunk = n.div_ceil(nthreads).max(1);

    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..nthreads)
            .map(|t| {
                let map = map.clone();
                let agents = agents.to_vec();
                scope.spawn(move || {
                    let start = t * chunk;
                    let end = (start + chunk).min(n);
                    (start..end)
                        .map(|g| {
                            let (block, offset) = if seat_blocks {
                                (g / np, g % np)
                            } else {
                                (g, 0)
                            };
                            let game_seed = seed
                                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                                .wrapping_add(block as u64 + 1);
                            let rotated: Vec<Agent4p> = (0..np)
                                .map(|s| agents[(s + offset) % agents.len()].clone())
                                .collect();
                            let forced = if seat_blocks {
                                Some(Player::from_index(offset))
                            } else {
                                None
                            };
                            play_game(
                                &map,
                                &rotated,
                                num_players,
                                game_seed,
                                max_moves,
                                forced,
                                finish_round,
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    })
}

/// Uniform-random self-play (diagnostic): all seats identical and unbiased, so
/// any seat skew here points at the engine, not the agent.
pub fn random_selfplay(
    map: &MapSpec,
    num_players: u8,
    games: u32,
    seed: u64,
    max_moves: u32,
    finish_round: bool,
) -> Vec<GameRecord> {
    let np = num_players as usize;
    let mut out = Vec::with_capacity(games as usize);
    for g in 0..games {
        let block = g as usize / np;
        let offset = g as usize % np;
        let gs = seed
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(block as u64 + 1);
        let mut game = map.start_game_start(num_players, gs, Player::from_index(offset));
        game.finish_round = finish_round;
        let mut rng = Rng::new(gs ^ 0x00C0_FFEE);
        let start = game.next_player().index().unwrap_or(0);
        let mut moves = 0u32;
        while !game.state.is_empty() && moves < max_moves {
            let actions = crate::puct::legal_actions(&game);
            if actions.is_empty() {
                break;
            }
            let a = actions[rng.below(actions.len() as u64) as usize];
            match TigrisAndEuphrates::apply(&mut game, a) {
                Some(s) => game = s,
                None => break,
            }
            moves += 1;
        }
        let hit_cap = moves >= max_moves && !game.state.is_empty();
        out.push(finalize(
            &game,
            start,
            moves,
            0,
            0,
            Vec::new(),
            hit_cap,
            [-1, -1, -1],
        ));
    }
    out
}

/// Replace an agent's search budget (cross-budget validation, E16).
fn with_sims(agent: &Agent4p, sims: u32) -> Agent4p {
    match agent {
        Agent4p::Az { cfg, net } => {
            let mut c = *cfg;
            c.sims = sims;
            Agent4p::Az {
                cfg: c,
                net: net.clone(),
            }
        }
        Agent4p::Puct(c) => {
            let mut c = *c;
            c.sims = sims;
            Agent4p::Puct(c)
        }
        Agent4p::Random => Agent4p::Random,
    }
}

/// Full pipeline: generate/evaluate maps, rank (E11–E16).
pub struct EvalConfig {
    pub num_players: u8,
    pub games: u32,
    pub game_seed: u64,
    pub max_moves: u32,
    pub agents: Vec<Agent4p>,
    pub maps: Vec<MapSpec>,
    pub gate: Gate,
    /// Search-budget levels for cross-budget validation (empty = single).
    pub budgets: Vec<u32>,
    /// Force every starter once per tile-bag seed (common random numbers).
    pub seat_blocks: bool,
    /// Optional rule: finish the round when the bag runs out (see `TnEGame`).
    pub finish_round: bool,
}

pub fn evaluate(mut cfg: EvalConfig) -> Vec<MapReport> {
    let base_agents = cfg.agents.clone();
    let mut reports: Vec<MapReport> = Vec::new();

    for map in cfg.maps.drain(..) {
        let (records, mut metrics) = if cfg.budgets.len() > 1 {
            let mut per_budget: Vec<(Vec<GameRecord>, Metrics)> = Vec::new();
            for &b in &cfg.budgets {
                let agents: Vec<Agent4p> = base_agents.iter().map(|a| with_sims(a, b)).collect();
                let recs = evaluate_map(
                    &map,
                    &agents,
                    cfg.num_players,
                    cfg.games,
                    cfg.game_seed,
                    cfg.max_moves,
                    cfg.seat_blocks,
                    cfg.finish_round,
                );
                let m = compute_metrics_with(&recs, cfg.num_players, cfg.gate);
                per_budget.push((recs, m));
            }
            let fairs: Vec<f64> = per_budget.iter().map(|(_, m)| m.fairness_score).collect();
            let mut delta = 0.0f64;
            for i in 0..fairs.len() {
                for j in (i + 1)..fairs.len() {
                    delta = delta.max((fairs[i] - fairs[j]).abs());
                }
            }
            let (recs, mut m) = per_budget.pop().unwrap();
            if delta > cfg.gate.budget_tolerance {
                m.rejected = true;
                m.reject_reason = Some(format!("cross-budget instability Δ={delta:.2}"));
            }
            (recs, m)
        } else {
            let recs = evaluate_map(
                &map,
                &base_agents,
                cfg.num_players,
                cfg.games,
                cfg.game_seed,
                cfg.max_moves,
                cfg.seat_blocks,
                cfg.finish_round,
            );
            let m = compute_metrics_with(&recs, cfg.num_players, cfg.gate);
            (recs, m)
        };

        metrics.num_players = cfg.num_players;
        reports.push(MapReport {
            name: map.name.clone(),
            geometry: map.geometry(),
            map,
            metrics,
            games_detail: records,
        });
    }

    rank(&mut reports);
    reports
}

/// Rank maps: accepted maps first, by combined score descending.
pub fn rank(reports: &mut [MapReport]) {
    reports.sort_by(|a, b| {
        a.metrics.rejected.cmp(&b.metrics.rejected).then(
            b.metrics
                .total_score
                .partial_cmp(&a.metrics.total_score)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
}

/// Human-readable summary of the ranked reports.
pub fn summary(reports: &[MapReport]) -> String {
    let mut s = String::new();
    s.push_str(
        "rank\tmap\tfair\tqual\ttotal\torder-win\tstarter\tmargin(order0..)\tconf\tmoves\tgeo\trejected\n",
    );
    for (i, r) in reports.iter().enumerate() {
        let m = &r.metrics;
        let np = m.num_players as usize;
        let wins: Vec<String> = (0..np)
            .map(|k| format!("{:.2}", m.win_rate_by_order[k]))
            .collect();
        let margins: Vec<String> = (0..np)
            .map(|k| format!("{:+.1}", m.avg_margin_by_order[k]))
            .collect();
        s.push_str(&format!(
            "{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{}\t{:+.2}\t{}\t{:.1}\t{:.1}\t{:.3}\t{}\n",
            i + 1,
            r.name,
            m.fairness_score,
            m.quality_score,
            m.total_score,
            wins.join("/"),
            m.starter_advantage,
            margins.join("/"),
            m.conflict_rate,
            m.avg_moves,
            r.geometry.score(m.num_players),
            m.rejected,
        ));
    }
    s
}

// ---------------------------------------------------------------------------
// Head-to-head strength harness (A28–A29 / AC-5)
// ---------------------------------------------------------------------------

fn elo_expected(a: f64, b: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf((b - a) / 400.0))
}

/// How well a candidate evaluator predicts the actual result.
///
/// `r` is Pearson correlation between the evaluator's mean seat-0-minus-seat-1
/// margin over a game and the game's real final score margin. `agree` is the
/// fraction of decided games whose margin sign agrees with the real margin
/// sign. A value of 0 means the evaluator is predicting noise.
pub struct EvalFit {
    pub name: String,
    pub r: f64,
    pub agree: f64,
}

fn pearson(xs: &[f64], ys: &[f64]) -> f64 {
    let n = xs.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let mut num = 0.0;
    let mut dx = 0.0;
    let mut dy = 0.0;
    for (&x, &y) in xs.iter().zip(ys) {
        let (a, b) = (x - mx, y - my);
        num += a * b;
        dx += a * a;
        dy += b * b;
    }
    if dx <= 0.0 || dy <= 0.0 {
        return 0.0;
    }
    num / (dx.sqrt() * dy.sqrt())
}

/// Score every candidate evaluator on the *same* games, so the comparison is
/// paired rather than two noisy win-rates being subtracted.
///
/// This exists because hand-designed evaluator terms are guesses, and a guess
/// that looks plausible can be worth nothing or actively harmful. Measuring a
/// candidate's correlation with the real final margin settles it in seconds,
/// where a head-to-head needs hundreds of games to resolve a few points.
pub fn eval_fit(
    games: u32,
    seed: u64,
    max_moves: u32,
    candidates: &[(&str, fn(&crate::game::TnEGame, Player) -> f64)],
) -> Vec<EvalFit> {
    let weights = EngineWeights::default();
    let mut margins: Vec<Vec<f64>> = (0..candidates.len()).map(|_| Vec::new()).collect();
    let mut finals = Vec::new();

    for g in 0..games {
        let game_seed = seed
            .wrapping_mul(0x9E3779B97F4A7C15)
            .wrapping_add(g as u64 + 1);
        let map = crate::maps::MapSpec::default_map();
        let mut game = map.start_game(2, game_seed);
        let mut p1 = build_engine(3, 0, game_seed, weights);
        let mut p2 = build_engine(3, 0, game_seed ^ 0x55, weights);

        let mut sums = vec![0.0f64; candidates.len()];
        let mut samples = 0.0f64;
        let mut moves = 0u32;

        while !game.state.is_empty() && moves < max_moves {
            let seat = game.next_player();
            let action = match seat {
                Player::Player1 => p1.choose_move(&game),
                Player::Player2 => p2.choose_move(&game),
                _ => None,
            };
            // Sample on seat 0's decisions only, so every game contributes the
            // same number of observations from the same side of the board.
            if seat == Player::Player1 {
                for (i, (_, f)) in candidates.iter().enumerate() {
                    sums[i] += f(&game, Player::Player1) - f(&game, Player::Player2);
                }
                samples += 1.0;
            }
            match action.and_then(|act| TigrisAndEuphrates::apply(&mut game, act)) {
                Some(next) => game = next,
                None => break,
            }
            moves += 1;
        }

        if samples == 0.0 {
            continue;
        }
        let real = game.players.get(Player::Player1).calculate_score() as f64
            - game.players.get(Player::Player2).calculate_score() as f64;
        if real == 0.0 {
            continue;
        }
        finals.push(real);
        for (i, s) in sums.iter().enumerate() {
            margins[i].push(s / samples);
        }
    }

    candidates
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            let m = &margins[i];
            let agree = if m.len() == finals.len() {
                let hits = m
                    .iter()
                    .zip(&finals)
                    .filter(|(&a, &b)| (a > 0.0) == (b > 0.0))
                    .count();
                hits as f64 / m.len() as f64
            } else {
                0.0
            };
            EvalFit {
                name: (*name).to_string(),
                r: pearson(m, &finals),
                agree,
            }
        })
        .collect()
}

/// Number of worker threads to use for a match of `games` games.
///
/// One thread per game does not scale. Each thread reserves a stack (16 MB by
/// default) AND holds a live search arena for whichever agent is thinking —
/// up to `sims` nodes of per-child arrays. A 500-game 4p arena therefore
/// wanted ~8 GB of stack reservation plus ~4.5 GB of arena, against ~9 GB
/// free, and the process was killed. Partitioning a fixed number of games
/// across the available cores gives identical results: the games are
/// independent and each is seeded from its index, so the only requirement is
/// that they be reassembled in order.
pub fn worker_threads(games: u32) -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    cores.clamp(1, games.max(1) as usize)
}

/// Candidate evaluators for [`eval_fit`].
fn cand_true_score(state: &crate::game::TnEGame, p: Player) -> f64 {
    state.players.get(p).calculate_score() as f64
}
fn cand_old(state: &crate::game::TnEGame, p: Player) -> f64 {
    state.players.get(p).get_eval(state, p) as f64
}
fn cand_modern(state: &crate::game::TnEGame, p: Player) -> f64 {
    crate::eval::modern_value(state, p) as f64
}
fn cand_final_only(state: &crate::game::TnEGame, p: Player) -> f64 {
    crate::eval::expected_final_score(state, p) as f64
}

/// The standard candidate set: the true score as a control, the incumbent
/// evaluator, and the bag-aware proposals.
pub fn default_eval_candidates() -> Vec<(&'static str, fn(&crate::game::TnEGame, Player) -> f64)> {
    vec![
        ("true_score(control)", cand_true_score),
        ("old get_eval", cand_old),
        ("modern_value", cand_modern),
        ("expected_final", cand_final_only),
    ]
}

pub fn eval_fit_summary(fits: &[EvalFit], games: u32) -> String {
    let mut s = format!("eval fit over {games} paired games:\n");
    for f in fits {
        s.push_str(&format!(
            "  {:<18} r={:+.3}  agrees with real margin {:>5.1}%\n",
            f.name,
            f.r,
            f.agree * 100.0
        ));
    }
    s
}

/// One seat's agent in a 4-player arena.
///
/// The alpha-beta engine is deliberately absent: its evaluator is a hardcoded
/// two-player difference and negamax negates on every seat change, which is
/// only valid zero-sum. Four players each maximise their own score, so the
/// search family for 4p is MCTS.
#[derive(Clone, Debug)]
pub enum Agent4p {
    Puct(PuctConfig),
    /// MCTS-maxⁿ guided by a learned policy/value, optionally blended with the
    /// hand-written evaluator.
    Az {
        cfg: crate::az::AzConfig,
        net: Option<crate::az::SharedNet>,
    },
    Random,
}

/// Aggregate standing of one agent across an arena.
#[derive(Clone, Debug)]
pub struct AgentStanding {
    /// Seat index this agent occupied.
    pub seat: usize,
    pub name: String,
    pub games: u32,
    /// Mean final score (the quantity the game actually rewards).
    pub avg_score: f64,
    /// Fraction of games finished first.
    pub win_rate: f64,
    /// Mean finishing position, 1 = best. 2.5 is exactly average in 4p.
    pub avg_rank: f64,
}

/// Play `games` 4-player games with one agent per seat and rank them.
///
/// This is the only honest way to measure 4p strength: a head-to-head is
/// ill-defined when three opponents share the win, and "beat the agent" is not
/// a well-defined event in a race. Average final score over many games is the
/// metric the game itself scores on.
pub fn arena_4p(
    map: &crate::maps::MapSpec,
    games: u32,
    agents: &[Agent4p],
    seed: u64,
    max_moves: u32,
) -> Vec<AgentStanding> {
    let per_game = arena_4p_games(map, games, agents, seed, max_moves);
    standings(agents, &per_game)
}

/// Paired A-vs-B gate. Seats alternate A,B,A,B; every setup is played again
/// with the seats rotated by one, so each setup is one sample (seat rotations
/// of one setup are not independent) and seat bias cancels.
/// Returns (mean score edge of A per game, its 95% half-width, A's win share).
pub fn paired_gate(
    map: &crate::maps::MapSpec,
    setups: u32,
    a: &Agent4p,
    b: &Agent4p,
    seed: u64,
    max_moves: u32,
) -> (f64, f64, f64) {
    let ab = [a.clone(), b.clone(), a.clone(), b.clone()];
    let ba = [b.clone(), a.clone(), b.clone(), a.clone()];
    let g1 = arena_4p_games(map, setups, &ab, seed, max_moves);
    let g2 = arena_4p_games(map, setups, &ba, seed, max_moves);
    let edge = |sc: &[u8], a_even: bool| {
        let (e, o) = (sc[0] as f64 + sc[2] as f64, sc[1] as f64 + sc[3] as f64);
        (if a_even { e - o } else { o - e }) / 2.0
    };
    let wins = |r: &[usize], a_even: bool| {
        r.iter()
            .enumerate()
            .filter(|(i, &k)| k == 0 && (i % 2 == 0) == a_even)
            .count() as f64
    };
    let d: Vec<f64> = g1
        .iter()
        .zip(&g2)
        .map(|((s1, _), (s2, _))| (edge(s1, true) + edge(s2, false)) / 2.0)
        .collect();
    let n = d.len().max(2) as f64;
    let mean = d.iter().sum::<f64>() / n;
    let var = d.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let wa: f64 = g1.iter().map(|(_, r)| wins(r, true)).sum::<f64>()
        + g2.iter().map(|(_, r)| wins(r, false)).sum::<f64>();
    let wall: f64 = g1
        .iter()
        .chain(&g2)
        .map(|(_, r)| r.iter().filter(|&&k| k == 0).count() as f64)
        .sum();
    (mean, 1.96 * (var / n).sqrt(), wa / wall.max(1.0))
}

fn arena_4p_games(
    map: &crate::maps::MapSpec,
    games: u32,
    agents: &[Agent4p],
    seed: u64,
    max_moves: u32,
) -> Vec<(Vec<u8>, Vec<usize>)> {
    assert!((2..=4).contains(&agents.len()), "arena needs 2..=4 seats");
    let nthreads = worker_threads(games);
    let chunk = (games as usize).div_ceil(nthreads).max(1);
    let per_game: Vec<(Vec<u8>, Vec<usize>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..nthreads as u32)
            .map(|t| {
                let map = map.clone();
                let agents = agents.to_vec();
                scope.spawn(move || {
                    let start = t as usize * chunk;
                    let end = (start + chunk).min(games as usize);
                    (start..end)
                        .map(|g| {
                            let game_seed = seed
                                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                                .wrapping_add(g as u64 + 1);
                            play_arena_game(&map, &agents, game_seed, max_moves)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    per_game
}

fn standings(agents: &[Agent4p], per_game: &[(Vec<u8>, Vec<usize>)]) -> Vec<AgentStanding> {
    let n = agents.len();

    let mut score_tot = vec![0.0f64; n];
    let mut win_tot = vec![0.0f64; n];
    let mut rank_tot = vec![0.0f64; n];
    let mut counted = 0.0f64;
    for (scores, ranks) in per_game {
        for seat in 0..n {
            score_tot[seat] += scores[seat] as f64;
            rank_tot[seat] += ranks[seat] as f64;
            if ranks[seat] == 0 {
                win_tot[seat] += 1.0;
            }
        }
        counted += 1.0;
    }

    agents
        .iter()
        .enumerate()
        .map(|(seat, a)| {
            let name = match a {
                Agent4p::Puct(c) => format!(
                    "puct(sims={},depth={},child={})",
                    c.sims, c.max_depth, c.max_children
                ),
                Agent4p::Az { cfg, net } => format!(
                    "az(sims={},depth={},child={},a={:.2},{})",
                    cfg.sims,
                    cfg.max_depth,
                    cfg.max_children,
                    cfg.alpha_value,
                    if net.is_some() { "net" } else { "heur" }
                ),
                Agent4p::Random => "random".to_string(),
            };
            let d = counted.max(1.0);
            AgentStanding {
                seat,
                name,
                games: counted as u32,
                avg_score: score_tot[seat] / d,
                win_rate: win_tot[seat] / d,
                avg_rank: rank_tot[seat] / d,
            }
        })
        .collect()
}

fn play_arena_game(
    map: &crate::maps::MapSpec,
    agents: &[Agent4p],
    seed: u64,
    max_moves: u32,
) -> (Vec<u8>, Vec<usize>) {
    let n = agents.len() as u8;
    let mut game = map.start_game(n, seed);
    let mut seats: Vec<Box<dyn Strategy<TigrisAndEuphrates>>> = agents
        .iter()
        .enumerate()
        .map(|(i, a)| match a {
            Agent4p::Puct(c) => Box::new(Puct::new(*c, seed ^ (0xA1 + i as u64 * 0x9E37)))
                as Box<dyn Strategy<TigrisAndEuphrates>>,
            Agent4p::Az { cfg, net } => Box::new(crate::az::AzAgent::new(
                *cfg,
                net.as_ref().map(|n| (**n).clone()),
                seed ^ (0xC7 + i as u64 * 0x9E37),
            )) as Box<dyn Strategy<TigrisAndEuphrates>>,
            Agent4p::Random => Box::new(minimax::Random::<TigrisAndEuphrates>::with_seed(
                seed ^ (0xB2 + i as u64),
            )),
        })
        .collect();

    let mut moves = 0u32;
    while !game.state.is_empty() && moves < max_moves {
        let seat = match game.next_player().index() {
            Some(s) => s,
            None => break,
        };
        let action = seats[seat].choose_move(&game);
        match action.and_then(|a| TigrisAndEuphrates::apply(&mut game, a)) {
            Some(next) => game = next,
            None => break,
        }
        moves += 1;
    }

    let scores: Vec<u8> = (0..n as usize)
        .map(|i| game.players.get(Player::from_index(i)).calculate_score())
        .collect();
    let order: Vec<(Player, u8)> = game.standings();
    let mut ranks = vec![n as usize; n as usize];
    for (r, (p, _)) in order.iter().enumerate() {
        if let Some(i) = p.index() {
            ranks[i] = r;
        }
    }
    (scores, ranks)
}

pub fn arena_4p_summary(s: &[AgentStanding]) -> String {
    let mut out = String::from("4p arena (ranked by mean final score)\n");
    for (i, a) in s.iter().enumerate() {
        out.push_str(&format!(
            "  {}. seat {}  {:<34} score={:>5.2}  win={:>5.1}%  avg_rank={:.2}\n",
            i + 1,
            a.seat,
            a.name,
            a.avg_score,
            a.win_rate * 100.0,
            a.avg_rank
        ));
    }
    out
}

/// Result of a two-player match between agents `A` and `B`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MatchResult {
    pub games: u32,
    pub a_wins: u32,
    pub b_wins: u32,
    pub draws: u32,
    pub elo_a: f64,
    pub elo_b: f64,
}

/// The agent on side A (the agent under test) of a head-to-head match.
#[derive(Clone, Copy, Debug)]
pub enum AgentA {
    Puct(PuctConfig),
    /// Iterative-deepening alpha-beta (TT + PVS + LMR) over the engine
    /// evaluator. `time_ms == 0` uses a fixed `depth`; otherwise a wall-clock
    /// budget.
    Engine {
        depth: u8,
        time_ms: u64,
        weights: EngineWeights,
    },
}

/// Who side B (the yardstick) plays.
#[derive(Clone, Copy, Debug)]
pub enum Opponent {
    Negamax { depth: u8 },
    Engine { depth: u8, time_ms: u64 },
    Random,
}

/// Iterative-deepening alpha-beta over the engine evaluator (2p).
pub(crate) fn build_engine(
    depth: u8,
    time_ms: u64,
    seed: u64,
    weights: EngineWeights,
) -> IterativeSearch<EngineEvaluator> {
    let opts = IterativeOptions::new()
        .with_countermoves()
        .with_countermove_history()
        // Null-move pruning is deliberately NOT enabled: T&E has no null move
        // (`Pass` spends one of the two actions in a turn, it does not hand the
        // position over). See `TigrisAndEuphrates::null_move`.
        //
        // T&E turns are two actions, so leaf evaluations should land on turn
        // boundaries: complete only every second ply so odd (mid-turn) depths
        // never become the returned move.
        .with_double_step_increment();
    let mut s = IterativeSearch::with_seed(EngineEvaluator::new(weights), opts, seed);
    if time_ms > 0 {
        s.set_timeout(Duration::from_millis(time_ms));
    } else {
        s.set_max_depth(depth);
    }
    s
}

fn build_opponent(opponent: Opponent, game_seed: u64) -> Box<dyn Strategy<TigrisAndEuphrates>> {
    match opponent {
        Opponent::Negamax { depth } => {
            Box::new(Negamax::with_seed(Evaluator::default(), depth, game_seed))
        }
        Opponent::Engine { depth, time_ms } => Box::new(build_engine(
            depth,
            time_ms,
            game_seed,
            EngineWeights::default(),
        )),
        Opponent::Random => Box::new(minimax::Random::<TigrisAndEuphrates>::with_seed(game_seed)),
    }
}

/// PUCT (`A`) vs an `opponent` (`B`), 2 players, seats alternated to control
/// turn-order bias.
pub fn head_to_head_2p(
    map: &MapSpec,
    games: u32,
    cfg: PuctConfig,
    opponent: Opponent,
    seed: u64,
    max_moves: u32,
) -> MatchResult {
    head_to_head_agent(map, games, AgentA::Puct(cfg), opponent, seed, max_moves)
}

/// Any agent (`A`) vs an `opponent` (`B`), 2 players, seats alternated. Games
/// are independent given their seeds, so they run in parallel across cores;
/// aggregation is order-preserving (deterministic).
pub fn head_to_head_agent(
    map: &MapSpec,
    games: u32,
    a_kind: AgentA,
    opponent: Opponent,
    seed: u64,
    max_moves: u32,
) -> MatchResult {
    // Bounded worker pool rather than one thread per game; see
    // `worker_threads` for why. Games are independent and each is seeded from
    // its index, so chunking preserves results exactly.
    let nthreads = worker_threads(games);
    let chunk = (games as usize).div_ceil(nthreads).max(1);
    let scores: Vec<f64> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..nthreads as u32)
            .map(|t| {
                let map = map.clone();
                scope.spawn(move || {
                    let start = t as usize * chunk;
                    let end = (start + chunk).min(games as usize);
                    (start..end)
                        .map(|g| {
                            play_head_to_head_game(
                                &map, a_kind, opponent, seed, max_moves, g as u32,
                            )
                        })
                        .collect::<Vec<f64>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });

    let mut elo_a = 1500.0f64;
    let mut elo_b = 1500.0f64;
    let mut a_wins = 0u32;
    let mut b_wins = 0u32;
    let mut draws = 0u32;
    for &a_score in &scores {
        let b_score = 1.0 - a_score;
        if a_score == 1.0 {
            a_wins += 1;
        } else if a_score == 0.0 {
            b_wins += 1;
        } else {
            draws += 1;
        }
        let ea = elo_expected(elo_a, elo_b);
        let eb = elo_expected(elo_b, elo_a);
        elo_a += 32.0 * (a_score - ea);
        elo_b += 32.0 * (b_score - eb);
    }

    MatchResult {
        games,
        a_wins,
        b_wins,
        draws,
        elo_a,
        elo_b,
    }
}

/// One seat-alternated game; returns side A's score (1/0.5/0).
fn play_head_to_head_game(
    map: &MapSpec,
    a_kind: AgentA,
    opponent: Opponent,
    seed: u64,
    max_moves: u32,
    g: u32,
) -> f64 {
    let a_is_p1 = g % 2 == 0;
    let game_seed = seed
        .wrapping_mul(0x9E3779B97F4A7C15)
        .wrapping_add(g as u64 + 1);
    let mut game = map.start_game(2, game_seed);

    let mut a: Box<dyn Strategy<TigrisAndEuphrates>> = match a_kind {
        AgentA::Puct(cfg) => Box::new(Puct::new(cfg, game_seed ^ 0xA1)),
        AgentA::Engine {
            depth,
            time_ms,
            weights,
        } => Box::new(build_engine(depth, time_ms, game_seed, weights)),
    };
    let mut b = build_opponent(opponent, game_seed);

    let mut moves = 0u32;
    while !game.state.is_empty() && moves < max_moves {
        let seat = match game.next_player().index() {
            Some(s) => s,
            None => break,
        };
        let a_to_move = (seat == 0) == a_is_p1;
        let action = if a_to_move {
            a.choose_move(&game)
        } else {
            b.choose_move(&game)
        };
        match action.and_then(|act| TigrisAndEuphrates::apply(&mut game, act)) {
            Some(next) => game = next,
            None => break,
        }
        moves += 1;
    }

    match game.winner() {
        Player::Player1 if a_is_p1 => 1.0,
        Player::Player2 if !a_is_p1 => 1.0,
        Player::None => 0.5,
        _ => 0.0,
    }
}

impl MatchResult {
    /// A's score in [0,1] with draws counted as half.
    pub fn a_score(&self) -> f64 {
        if self.games == 0 {
            return 0.5;
        }
        (self.a_wins as f64 + 0.5 * self.draws as f64) / self.games as f64
    }

    /// 95% Wilson score interval for [`MatchResult::a_score`].
    ///
    /// A raw win rate over a few dozen games is not a measurement — at 28 games
    /// the interval is roughly ±17 points, wide enough to call a real
    /// improvement noise. Gating a claim on the *lower* bound of this interval
    /// is what makes a ladder rung mean anything.
    pub fn a_score_ci95(&self) -> (f64, f64) {
        let n = self.games as f64;
        if n == 0.0 {
            return (0.0, 1.0);
        }
        let p = self.a_score();
        let z = 1.959_963_985_f64;
        let denom = 1.0 + z * z / n;
        let centre = (p + z * z / (2.0 * n)) / denom;
        let margin = z * ((p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt()) / denom;
        ((centre - margin).max(0.0), (centre + margin).min(1.0))
    }

    /// True when the lower bound of [`MatchResult::a_score_ci95`] clears 50%,
    /// i.e. A is demonstrably stronger than B rather than merely ahead.
    pub fn a_beats_b_significantly(&self) -> bool {
        self.a_score_ci95().0 > 0.5
    }

    pub fn summary(&self) -> String {
        let (lo, hi) = self.a_score_ci95();
        format!(
            "A {}-{} B ({} draws) over {} games; A score {:.1}% [95% CI {:.1}%..{:.1}%]{}; \
             Elo A={:.0} B={:.0} (Δ={:+.0})",
            self.a_wins,
            self.b_wins,
            self.draws,
            self.games,
            self.a_score() * 100.0,
            lo * 100.0,
            hi * 100.0,
            if self.a_beats_b_significantly() {
                ", significant"
            } else {
                ""
            },
            self.elo_a,
            self.elo_b,
            self.elo_a - self.elo_b
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::generate_maps;

    fn fast_cfg() -> Agent4p {
        Agent4p::Puct(PuctConfig {
            sims: 24,
            ..Default::default()
        })
    }

    #[test]
    fn two_player_draws_and_capped_games_have_no_winner() {
        let mut game = TnEGame::with_start(2, 9, Player::Player1);
        for i in 0..2 {
            game.players.0[i].score_red = 3;
            game.players.0[i].score_blue = 3;
            game.players.0[i].score_green = 3;
            game.players.0[i].score_black = 3;
        }
        let record = finalize(&game, 0, 10, 0, 0, Vec::new(), false, [-1; 3]);
        assert_eq!(record.winner_seat, None, "2p equal score is a draw");

        game.players.0[0].score_red = 4;
        game.players.0[0].score_blue = 4;
        game.players.0[0].score_green = 4;
        game.players.0[0].score_black = 4;
        let record = finalize(&game, 0, 10, 0, 0, Vec::new(), true, [-1; 3]);
        assert_eq!(record.winner_seat, None, "a capped game has no winner");
    }

    #[test]
    fn default_map_is_playable() {
        let m = MapSpec::default_map();
        assert!(m.is_playable(4).is_ok(), "{:?}", m.is_playable(4));
        assert_eq!(m.temple_positions().len(), 10);
    }

    #[test]
    fn generated_maps_are_playable() {
        for players in [2u8, 3, 4] {
            let maps = generate_maps(5, 123);
            assert_eq!(maps.len(), 5);
            for m in &maps {
                assert!(
                    m.is_playable(players).is_ok(),
                    "{} ({}p): {:?}",
                    m.name,
                    players,
                    m.is_playable(players)
                );
                assert!(m.has_reachable_water_square());
            }
        }
    }

    #[test]
    fn selfplay_2p_terminates() {
        let rec = play_game(
            &MapSpec::default_map(),
            &[fast_cfg()],
            2,
            7,
            400,
            None,
            false,
        );
        assert!(rec.moves > 0);
    }

    #[test]
    fn selfplay_3p_terminates() {
        let rec = play_game(
            &MapSpec::default_map(),
            &[fast_cfg()],
            3,
            11,
            400,
            None,
            false,
        );
        assert!(rec.moves > 0);
    }

    #[test]
    fn selfplay_4p_terminates() {
        let rec = play_game(
            &MapSpec::default_map(),
            &[fast_cfg()],
            4,
            42,
            600,
            None,
            false,
        );
        assert!(rec.moves > 0);
    }

    #[test]
    fn rollout_search_runs() {
        // Exercises the completed-round rollout path (A5, gap 6).
        let mut game = MapSpec::default_map().start_game(4, 1);
        let cfg = PuctConfig {
            sims: 8,
            depth_cap: 4,
            ..Default::default()
        };
        let mut agent = Puct::new(cfg, 1);
        let action = agent.choose_move(&game);
        assert!(action.is_some());
        game.process(action.unwrap()).unwrap();
        assert!(agent.report().cap_hits > 0 || agent.report().sims > 0);
    }

    /// The 95% interval is what makes a ladder rung mean anything: a raw win
    /// rate over a few dozen games cannot distinguish a real improvement from
    /// noise.
    #[test]
    fn head_to_head_reports_a_confidence_interval() {
        let mk = |games: u32, a: u32, b: u32, d: u32| MatchResult {
            games,
            a_wins: a,
            b_wins: b,
            draws: d,
            elo_a: 1500.0,
            elo_b: 1500.0,
        };

        // A dead heat must never read as a win, however many games.
        let tie = mk(400, 200, 200, 0);
        assert!(!tie.a_beats_b_significantly());

        // A narrow edge over few games must not read as a win either.
        let noisy = mk(28, 16, 11, 1);
        assert!(
            !noisy.a_beats_b_significantly(),
            "16-11-1 over 28 games must not be significant"
        );

        // The same 57% edge over 400 games should be decisive.
        let solid = mk(400, 232, 168, 0);
        assert!(solid.a_beats_b_significantly());

        // The interval must actually narrow as evidence accumulates.
        let few = mk(28, 16, 11, 1).a_score_ci95();
        let many = mk(400, 232, 168, 0).a_score_ci95();
        assert!(
            (many.1 - many.0) < (few.1 - few.0),
            "wider sample must give a narrower interval"
        );

        // It must contain the point estimate.
        let (lo, hi) = solid.a_score_ci95();
        assert!(lo <= 0.58 && 0.58 <= hi, "CI {lo}..{hi} must contain 0.58");
    }

    #[test]
    fn gate_is_statistical() {
        // Too few games -> never rejected on fairness.
        let rec = play_game(
            &MapSpec::default_map(),
            &[fast_cfg()],
            4,
            3,
            200,
            None,
            false,
        );
        let m = compute_metrics_with(&[rec], 4, Gate::default());
        assert!(!m.rejected, "gate must not reject below min games");
    }

    #[test]
    fn evaluate_pipeline_runs() {
        let cfg = EvalConfig {
            num_players: 4,
            games: 3,
            game_seed: 99,
            max_moves: 300,
            agents: vec![fast_cfg()],
            maps: generate_maps(2, 5),
            gate: Gate::default(),
            budgets: vec![],
            seat_blocks: true,
            finish_round: false,
        };
        let reports = evaluate(cfg);
        assert_eq!(reports.len(), 2);
        for r in &reports {
            assert_eq!(r.metrics.games, 3);
            assert_eq!(r.games_detail.len(), 3);
        }
    }

    fn synthetic(start: usize, winner: usize) -> GameRecord {
        GameRecord {
            num_players: 4,
            winner_seat: Some(winner),
            scores: [5, 4, 3, 2],
            treasures: [0; 4],
            raw_points: [[0; 4]; 4],
            moves: 100,
            conflicts: 1,
            monuments: 0,
            start_seat: start,
            opening: vec![1, 2, 3, 4],
            finish_margin: 1,
            hit_cap: false,
            leader_samples: [winner as i8, winner as i8, winner as i8],
            winner_profile: 0,
        }
    }

    /// Fairness is a turn-order question. Seat 3 winning every game is only a
    /// seat bias if seat 3 is the starter; if seat 3 starts every game, the
    /// same data is a starter advantage and must land in order 0.
    #[test]
    fn order_win_rate_tracks_the_starter_not_seat_zero() {
        let recs: Vec<GameRecord> = (0..40).map(|_| synthetic(3, 3)).collect();
        let m = compute_metrics_with(&recs, 4, Gate::default());
        assert_eq!(m.win_rate_by_seat[3], 1.0);
        assert_eq!(m.win_rate_by_order[0], 1.0);
        assert_eq!(m.win_rate_by_order[1], 0.0);
        assert!((m.starter_win_rate - 1.0).abs() < 1e-9);
        assert!(m.starter_advantage > 0.7);
        assert!(m.rejected, "a guaranteed starter win must be gated out");
    }

    #[test]
    fn seat_blocks_force_every_starter_once() {
        let recs = evaluate_map(
            &MapSpec::default_map(),
            &[fast_cfg()],
            4,
            4,
            5,
            400,
            true,
            false,
        );
        let starts: Vec<usize> = recs.iter().map(|r| r.start_seat).collect();
        assert_eq!(starts, vec![0, 1, 2, 3]);
    }

    /// 1..=3 separate rivers, each a real watercourse; ponds are widenings of
    /// a river, never floating.
    #[test]
    fn generated_rivers_are_real_watercourses() {
        for m in generate_maps(8, 321) {
            let g = m.geometry();
            assert!(
                (1..=3).contains(&g.river_components),
                "{}: {} rivers",
                m.name,
                g.river_components
            );
            assert!(
                g.river_min_component >= 8,
                "{}: smallest river {} cells",
                m.name,
                g.river_min_component
            );
            assert!(
                (1..=2).contains(&g.pond_count),
                "{}: {} ponds",
                m.name,
                g.pond_count
            );
            assert!(
                g.river_min_edge_touches >= 2,
                "{}: a river starts or stops mid-map",
                m.name
            );
            assert_eq!(
                g.river_inland_dead_ends, 0,
                "{}: a branch ends in open land",
                m.name
            );
        }
    }

    #[test]
    fn map_sequence_is_deterministic() {
        assert_eq!(generate_maps(4, 77), generate_maps(4, 77));
    }

    #[test]
    fn default_map_satisfies_the_locked_geometry() {
        let g = MapSpec::default_map().geometry();
        assert_eq!(g.pond_count, 1);
        assert_eq!(g.temple_count, 10);
        assert!(g.min_temple_spacing >= 4);
        assert!(g.leader_slots >= 16, "only {} slots", g.leader_slots);
        assert!(MapSpec::default_map().geometry().score(4) > 0.5);
    }

    fn bare_game(finish_round: bool) -> TnEGame {
        let mut g = MapSpec::default_map().start_game_start(4, 1, Player::Player1);
        g.finish_round = finish_round;
        g.bag = crate::game::Tiles {
            red: 1,
            black: 0,
            green: 0,
            blue: 0,
        };
        for i in 0..4 {
            let p = &mut g.players.0[i];
            p.hand_red = 0;
            p.hand_black = 0;
            p.hand_green = 0;
            p.hand_blue = 0;
        }
        g
    }

    fn play_turns(g: &mut TnEGame, max_turns: u32) -> u32 {
        let mut turns = 0;
        while !g.state.is_empty() && turns < max_turns {
            for _ in 0..2 {
                if g.state.is_empty() {
                    break;
                }
                let _ = g.process(Action::Pass);
            }
            turns += 1;
        }
        turns
    }

    /// The old rule truncates the round when the bag cannot fill a hand.
    #[test]
    fn empty_bag_ends_the_game_mid_round_by_default() {
        let mut g = bare_game(false);
        assert_eq!(play_turns(&mut g, 20), 1);
    }

    /// `finish_round` keeps playing until every seat has had the same number of
    /// turns, with hands shrinking instead of the game stopping.
    #[test]
    fn finish_round_gives_every_seat_one_turn() {
        let mut g = bare_game(true);
        assert_eq!(play_turns(&mut g, 20), 4);
        assert!(g.state.is_empty());
        assert_eq!(g.player_turn, g.start_player);
        assert_eq!(g.bag.sum(), 0);
    }

    fn treasure_game(finish_round: bool) -> TnEGame {
        let mut g = MapSpec::default_map().start_game_start(4, 1, Player::Player1);
        g.finish_round = finish_round;
        g.bag = crate::game::Tiles {
            red: 100,
            black: 0,
            green: 0,
            blue: 0,
        };
        let treasures: Vec<_> = g.board.treasures.iter().collect();
        for (i, p) in treasures.into_iter().enumerate() {
            if i >= 2 {
                g.board.treasures.reset(p);
            }
        }
        g
    }

    /// The treasure end condition must obey `finish_round` too, otherwise it
    /// truncates the round the same way the empty bag used to.
    #[test]
    fn two_treasures_end_the_game_mid_round_by_default() {
        let mut g = treasure_game(false);
        assert_eq!(play_turns(&mut g, 20), 1);
    }

    #[test]
    fn finish_round_applies_to_the_treasure_end_condition() {
        let mut g = treasure_game(true);
        assert_eq!(play_turns(&mut g, 20), 4);
        assert!(g.state.is_empty());
        assert_eq!(g.player_turn, g.start_player);
    }

    #[test]
    fn builtin_maps_are_playable() {
        let names: Vec<String> = crate::maps::builtin_maps()
            .iter()
            .map(|m| m.name.clone())
            .collect();
        assert_eq!(
            names,
            vec!["default", "twin-bends", "long-bend", "the-fork"]
        );
        for m in crate::maps::builtin_maps() {
            assert!(
                m.is_playable(4).is_ok(),
                "{}: {:?}",
                m.name,
                m.is_playable(4)
            );
            assert_eq!(m.geometry().pond_count, 1, "{}", m.name);
        }
    }

    #[test]
    fn head_to_head_runs() {
        let cfg = PuctConfig {
            sims: 8,
            ..PuctConfig::default()
        };
        let r = head_to_head_2p(
            &MapSpec::default_map(),
            2,
            cfg,
            Opponent::Negamax { depth: 1 },
            5,
            300,
        );
        assert_eq!(r.games, 2);
        assert_eq!(r.a_wins + r.b_wins + r.draws, 2);
    }
}
