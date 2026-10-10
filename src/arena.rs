//! Self-play harness and procedural-map evaluation pipeline.
//!
//! PRD refs: 004 §3–§8 (E7–E18), 003 §8 (A28–A29).

use crate::eval::EvalWeights;
use crate::game::{Action, Player, Rng, TnEGame};
use crate::maps::MapSpec;
use crate::puct::{Puct, PuctConfig};
use crate::solver::{Evaluator, TigrisAndEuphrates};
use minimax::{Game, Negamax, Strategy};
use serde::{Deserialize, Serialize};

/// Configuration for one agent "personality" (PRD 004 §7 mixes these).
#[derive(Clone, Copy, Debug)]
pub struct AgentConfig {
    pub sims: u32,
    pub depth_cap: u32,
    pub regret_lambda: f32,
    pub weights: EvalWeights,
    pub max_time_ms: Option<u64>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        AgentConfig {
            sims: 200,
            depth_cap: 0,
            regret_lambda: 0.0,
            weights: EvalWeights::default(),
            max_time_ms: None,
        }
    }
}

impl AgentConfig {
    fn make(&self, seed: u64) -> Puct {
        let cfg = PuctConfig {
            sims: self.sims,
            depth_cap: self.depth_cap,
            regret_lambda: self.regret_lambda,
            max_time_ms: self.max_time_ms,
            ..PuctConfig::default()
        };
        Puct::new(cfg, seed).with_evaluator(crate::eval::DomainEvaluator::with_weights(self.weights))
    }
}

/// Statistical gate for map fairness (PRD 004 §5, E11–E12).
///
/// A map is rejected only when there is enough evidence that a seat's win rate
/// lies outside the equivalence band `1/np ± margin` (95% Wilson CI disjoint
/// from the band), or when cross-budget results are unstable.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    /// Practical-equivalence half-width for seat win rates.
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
}

/// Play one complete game on `map` with one agent config per seat.
///
/// Agents get *per-game, per-seat random* search seeds so a fixed seat never
/// has a systematic RNG advantage (seat-bias control).
pub fn play_game(
    map: &MapSpec,
    configs: &[AgentConfig],
    num_players: u8,
    seed: u64,
    max_moves: u32,
) -> GameRecord {
    let mut game = map.start_game(num_players, seed);

    let mut srng = Rng::new(seed ^ 0xDEAD_BEEF_CAFE_F00D);
    let agent_seeds: Vec<u64> = (0..num_players).map(|_| srng.next_u64()).collect();
    let mut agents: Vec<Puct> = (0..num_players as usize)
        .map(|s| configs[s % configs.len()].make(agent_seeds[s]))
        .collect();

    let start_seat = game.next_player().index().unwrap_or(0);
    let mut moves = 0u32;
    let mut conflicts = 0u32;
    let mut monuments = 0u32;
    let mut opening: Vec<u32> = Vec::new();

    while !game.state.is_empty() && moves < max_moves {
        let seat = match game.next_player().index() {
            Some(s) => s,
            None => break,
        };
        let Some(action) = agents[seat].choose_move(&game) else {
            break;
        };

        if opening.len() < num_players as usize * 2 {
            opening.push(crate::eval::Factor::from(&action).key());
        }

        let had_conflict =
            game.internal_conflict.is_some() || game.external_conflict.is_some();
        match TigrisAndEuphrates::apply(&mut game, action) {
            Some(next) => game = next,
            None => break,
        }
        if !had_conflict
            && (game.internal_conflict.is_some() || game.external_conflict.is_some())
        {
            conflicts += 1;
        }
        if matches!(action, Action::BuildMonument(_)) {
            monuments += 1;
        }
        moves += 1;
    }

    let hit_cap = moves >= max_moves && !game.state.is_empty();
    finalize(&game, start_seat, moves, conflicts, monuments, opening, hit_cap)
}

fn finalize(
    game: &TnEGame,
    start_seat: usize,
    moves: u32,
    conflicts: u32,
    monuments: u32,
    opening: Vec<u32>,
    hit_cap: bool,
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
    let winner_seat = standings.first().and_then(|(p, _)| p.index());
    let best = standings.first().map(|(_, s)| *s as i32).unwrap_or(0);
    let second = standings.get(1).map(|(_, s)| *s as i32).unwrap_or(best);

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
    }
}

/// Aggregate metrics for one map (PRD 004 §4).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metrics {
    pub games: u32,
    pub num_players: u8,
    pub win_rate_by_seat: [f64; 4],
    pub win_rate_ci_low: [f64; 4],
    pub win_rate_ci_high: [f64; 4],
    pub avg_score_by_seat: [f64; 4],
    pub score_ci_low: [f64; 4],
    pub score_ci_high: [f64; 4],
    pub first_player_advantage: f64,
    pub starter_win_rate: f64,
    pub avg_moves: f64,
    pub cap_rate: f64,
    pub conflict_rate: f64,
    pub monument_rate: f64,
    pub runaway_rate: f64,
    pub opening_diversity: f64,
    pub scoring_diversity: f64,
    pub scoring_histogram: [u32; 4],
    pub seat_chi2: f64,
    pub fairness_score: f64,
    pub quality_score: f64,
    pub total_score: f64,
    pub cross_budget_delta: f64,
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

/// Shannon entropy (normalised to [0,1] over `bins` outcomes).
fn normalised_entropy(counts: &[u32], bins: usize) -> f64 {
    let total: u32 = counts.iter().sum();
    if total == 0 || bins <= 1 {
        return 0.0;
    }
    let mut h = 0.0;
    for &c in counts {
        if c > 0 {
            let p = c as f64 / total as f64;
            h -= p * p.ln();
        }
    }
    h / (bins as f64).ln()
}

pub fn compute_metrics(records: &[GameRecord], num_players: u8) -> Metrics {
    compute_metrics_with(records, num_players, Gate::default())
}

pub fn compute_metrics_with(records: &[GameRecord], num_players: u8, gate: Gate) -> Metrics {
    let n = records.len() as f64;
    let np = num_players as usize;
    let mut seat_wins = [0u32; 4];
    let mut seat_score_sum = [0f64; 4];
    let mut seat_scores: [Vec<f64>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut total_moves = 0u32;
    let mut cap_hits = 0u32;
    let mut total_conflicts = 0u32;
    let mut total_monuments = 0u32;
    let mut opening_counts: std::collections::HashMap<Vec<u32>, u32> =
        std::collections::HashMap::new();
    let mut colour_counts = [0u32; 4];
    let mut runaways = 0u32;

    for r in records {
        if let Some(w) = r.winner_seat {
            if w < 4 {
                seat_wins[w] += 1;
            }
        }
        for i in 0..np {
            seat_score_sum[i] += r.scores[i] as f64;
            seat_scores[i].push(r.scores[i] as f64);
        }
        total_moves += r.moves;
        if r.hit_cap {
            cap_hits += 1;
        }
        total_conflicts += r.conflicts;
        total_monuments += r.monuments;
        *opening_counts.entry(r.opening.clone()).or_insert(0) += 1;
        for i in 0..np {
            for c in 0..4 {
                colour_counts[c] += r.raw_points[i][c];
            }
        }
        if r.finish_margin >= 4 {
            runaways += 1;
        }
    }

    let mut win_rate = [0f64; 4];
    let mut ci_low = [0f64; 4];
    let mut ci_high = [0f64; 4];
    let mut avg_score = [0f64; 4];
    let mut score_ci_low = [0f64; 4];
    let mut score_ci_high = [0f64; 4];
    for i in 0..np {
        win_rate[i] = seat_wins[i] as f64 / n.max(1.0);
        let (lo, hi) = wilson(seat_wins[i] as f64, n, 1.96);
        ci_low[i] = lo;
        ci_high[i] = hi;
        avg_score[i] = seat_score_sum[i] / n.max(1.0);
        let (slo, shi) = bootstrap_mean_ci(&seat_scores[i], 500, 0xB007 ^ (i as u64));
        score_ci_low[i] = slo;
        score_ci_high[i] = shi;
    }

    let expected = 1.0 / np.max(1) as f64;
    let max_dev = (0..np)
        .map(|i| (win_rate[i] - expected).abs())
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

    let first_adv = win_rate[0] - expected;

    // Fraction of games won by whoever started (first-player advantage).
    let starter_wins = records
        .iter()
        .filter(|r| r.winner_seat == Some(r.start_seat))
        .count() as f64;
    let starter_win_rate = starter_wins / n.max(1.0);

    let conflict_rate = if n > 0.0 { total_conflicts as f64 / n } else { 0.0 };
    let monument_rate = if n > 0.0 { total_monuments as f64 / n } else { 0.0 };
    let runaway_rate = runaways as f64 / n.max(1.0);
    let cap_rate = cap_hits as f64 / n.max(1.0);
    let opening_diversity = normalised_entropy(
        &opening_counts.values().copied().collect::<Vec<_>>(),
        records.len().max(1),
    );
    let scoring_diversity = normalised_entropy(&colour_counts, 4);

    let interaction = (conflict_rate / 3.0).min(1.0);
    let build = monument_rate.min(1.0);
    let quality = (0.35 * interaction
        + 0.15 * build
        + 0.2 * (1.0 - runaway_rate)
        + 0.2 * opening_diversity
        + 0.1 * scoring_diversity)
        .clamp(0.0, 1.0);

    let total_score = 0.6 * fairness + 0.4 * quality;

    // Statistical gate (E11–E12): reject only with enough evidence.
    let gate_games_ok = records.len() as u32 >= gate.min_games;
    let band_lo = expected - gate.margin;
    let band_hi = expected + gate.margin;
    let seat_outside = (0..np).any(|i| ci_high[i] < band_lo || ci_low[i] > band_hi);
    let rejected = gate_games_ok && seat_outside;
    let reject_reason = if rejected {
        let worst = (0..np)
            .max_by(|&a, &b| {
                (win_rate[a] - expected)
                    .abs()
                    .partial_cmp(&(win_rate[b] - expected).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(0);
        Some(format!(
            "seat {} win rate {:.2} outside {:.2}–{:.2} (95% CI [{:.2},{:.2}])",
            worst,
            win_rate[worst],
            band_lo,
            band_hi,
            ci_low[worst],
            ci_high[worst]
        ))
    } else {
        None
    };

    Metrics {
        games: records.len() as u32,
        num_players,
        win_rate_by_seat: win_rate,
        win_rate_ci_low: ci_low,
        win_rate_ci_high: ci_high,
        avg_score_by_seat: avg_score,
        score_ci_low,
        score_ci_high,
        first_player_advantage: first_adv,
        starter_win_rate,
        avg_moves: total_moves as f64 / n.max(1.0),
        cap_rate,
        conflict_rate,
        monument_rate,
        runaway_rate,
        opening_diversity,
        scoring_diversity,
        scoring_histogram: colour_counts,
        seat_chi2: chi2,
        fairness_score: fairness,
        quality_score: quality,
        total_score,
        cross_budget_delta: 0.0,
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
    pub metrics: Metrics,
    #[serde(default)]
    pub games_detail: Vec<GameRecord>,
}

/// Run `games` self-play games on one map, rotating agent configs through
/// seats and varying seeds (E7–E10).
pub fn evaluate_map(
    map: &MapSpec,
    configs: &[AgentConfig],
    num_players: u8,
    games: u32,
    seed: u64,
    max_moves: u32,
) -> Vec<GameRecord> {
    let mut records = Vec::with_capacity(games as usize);
    for g in 0..games {
        let rotated: Vec<AgentConfig> = (0..num_players as usize)
            .map(|s| configs[(s + g as usize) % configs.len()])
            .collect();
        let game_seed = seed.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(g as u64 + 1);
        records.push(play_game(map, &rotated, num_players, game_seed, max_moves));
    }
    records
}

/// Uniform-random self-play (diagnostic): all seats identical and unbiased, so
/// any seat skew here points at the engine, not the agent.
pub fn random_selfplay(
    map: &MapSpec,
    num_players: u8,
    games: u32,
    seed: u64,
    max_moves: u32,
) -> Vec<GameRecord> {
    let mut out = Vec::with_capacity(games as usize);
    for g in 0..games {
        let gs = seed.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(g as u64 + 1);
        let mut game = map.start_game(num_players, gs);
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
        out.push(finalize(&game, start, moves, 0, 0, Vec::new(), hit_cap));
    }
    out
}

/// Full pipeline: generate/evaluate maps, rank (E11–E16).
pub struct EvalConfig {
    pub num_players: u8,
    pub games: u32,
    pub seed: u64,
    pub game_seed: u64,
    pub max_moves: u32,
    pub configs: Vec<AgentConfig>,
    pub maps: Vec<MapSpec>,
    pub gate: Gate,
    /// Search-budget levels for cross-budget validation (empty = single).
    pub budgets: Vec<u32>,
}

pub fn evaluate(mut cfg: EvalConfig) -> Vec<MapReport> {
    let base_configs = cfg.configs.clone();
    let mut reports: Vec<MapReport> = Vec::new();

    for map in cfg.maps.drain(..) {
        let (records, mut metrics) = if cfg.budgets.len() > 1 {
            let mut per_budget: Vec<(Vec<GameRecord>, Metrics)> = Vec::new();
            for &b in &cfg.budgets {
                let c = AgentConfig {
                    sims: b,
                    ..base_configs[0]
                };
                let recs = evaluate_map(
                    &map,
                    &[c],
                    cfg.num_players,
                    cfg.games,
                    cfg.game_seed,
                    cfg.max_moves,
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
            m.cross_budget_delta = delta;
            if delta > cfg.gate.budget_tolerance {
                m.rejected = true;
                m.reject_reason = Some(format!("cross-budget instability Δ={delta:.2}"));
            }
            (recs, m)
        } else {
            let recs = evaluate_map(
                &map,
                &base_configs,
                cfg.num_players,
                cfg.games,
                cfg.game_seed,
                cfg.max_moves,
            );
            let m = compute_metrics_with(&recs, cfg.num_players, cfg.gate);
            (recs, m)
        };

        metrics.num_players = cfg.num_players;
        reports.push(MapReport {
            name: map.name.clone(),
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
        a.metrics
            .rejected
            .cmp(&b.metrics.rejected)
            .then(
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
    s.push_str("rank\tmap\tfairness\tquality\ttotal\twin-by-seat\tconflicts\tmoves\trejected\n");
    for (i, r) in reports.iter().enumerate() {
        let m = &r.metrics;
        let wins: Vec<String> = (0..m.num_players as usize)
            .map(|k| format!("{:.2}", m.win_rate_by_seat[k]))
            .collect();
        s.push_str(&format!(
            "{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{}\t{:.1}\t{:.1}\t{}\n",
            i + 1,
            r.name,
            m.fairness_score,
            m.quality_score,
            m.total_score,
            wins.join("/"),
            m.conflict_rate,
            m.avg_moves,
            m.rejected,
        ));
    }
    s
}

/// Convenience: number of seats for a player count.
pub fn seats(num_players: u8) -> Vec<Player> {
    Player::seats(num_players)
}

/// Expose for callers that just want a single move's search report.
pub fn search_report(
    configs: &[AgentConfig],
    state: &TnEGame,
    seed: u64,
) -> crate::puct::SearchReport {
    let mut agent = configs[0].make(seed);
    let action = agent.choose_move(state);
    let _ = action;
    agent.report()
}

// ---------------------------------------------------------------------------
// Head-to-head strength harness (A28–A29 / AC-5)
// ---------------------------------------------------------------------------

fn elo_expected(a: f64, b: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf((b - a) / 400.0))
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

/// Whom PUCT plays against in the head-to-head harness.
#[derive(Clone, Copy, Debug)]
pub enum Opponent {
    Negamax { depth: u8 },
    Random,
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
    let sims = cfg.sims;
    let _ = sims;
    let mut elo_a = 1500.0f64;
    let mut elo_b = 1500.0f64;
    let mut a_wins = 0u32;
    let mut b_wins = 0u32;
    let mut draws = 0u32;

    for g in 0..games {
        let a_is_p1 = g % 2 == 0;
        let game_seed = seed.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(g as u64 + 1);
        let mut game = map.start_game(2, game_seed);

        let mut a = Puct::new(cfg, game_seed ^ 0xA1);
        let mut b: Box<dyn Strategy<TigrisAndEuphrates>> = match opponent {
            Opponent::Negamax { depth } => Box::new(Negamax::new(Evaluator::default(), depth)),
            Opponent::Random => Box::new(minimax::Random::<TigrisAndEuphrates>::new()),
        };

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

        let winner = game.winner();
        let (a_score, b_score) = match winner {
            Player::Player1 => {
                if a_is_p1 {
                    (1.0, 0.0)
                } else {
                    (0.0, 1.0)
                }
            }
            Player::Player2 => {
                if a_is_p1 {
                    (0.0, 1.0)
                } else {
                    (1.0, 0.0)
                }
            }
            _ => (0.5, 0.5),
        };
        if a_score == 1.0 {
            a_wins += 1;
        } else if b_score == 1.0 {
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

impl MatchResult {
    pub fn summary(&self) -> String {
        format!(
            "PUCT vs Negamax: A {}-{} B ({} draws) over {} games; Elo A={:.0} B={:.0} (Δ={:+.0})",
            self.a_wins,
            self.b_wins,
            self.draws,
            self.games,
            self.elo_a,
            self.elo_b,
            self.elo_a - self.elo_b
        )
    }
}

/// Ensure trait bounds are referenced in no-feature builds.
#[allow(dead_code)]
fn _assert_game_bound() {
    fn _f<G: Game>() {}
    _f::<TigrisAndEuphrates>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::generate_maps;

    fn fast_cfg() -> AgentConfig {
        AgentConfig {
            sims: 24,
            depth_cap: 0,
            regret_lambda: 0.0,
            ..Default::default()
        }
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
            let maps = generate_maps(5, players, 123);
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
        let rec = play_game(&MapSpec::default_map(), &[fast_cfg()], 2, 7, 400);
        assert!(rec.moves > 0);
    }

    #[test]
    fn selfplay_3p_terminates() {
        let rec = play_game(&MapSpec::default_map(), &[fast_cfg()], 3, 11, 400);
        assert!(rec.moves > 0);
    }

    #[test]
    fn selfplay_4p_terminates() {
        let rec = play_game(&MapSpec::default_map(), &[fast_cfg()], 4, 42, 600);
        assert!(rec.moves > 0);
    }

    #[test]
    fn rollout_search_runs() {
        // Exercises the completed-round rollout path (A5, gap 6).
        let mut game = MapSpec::default_map().start_game(4, 1);
        let cfg = AgentConfig {
            sims: 8,
            depth_cap: 4,
            ..Default::default()
        };
        let mut agent = cfg.make(1);
        let action = agent.choose_move(&game);
        assert!(action.is_some());
        game.process(action.unwrap()).unwrap();
        assert!(agent.report().cap_hits > 0 || agent.report().sims > 0);
    }

    #[test]
    fn gate_is_statistical() {
        // Too few games -> never rejected on fairness.
        let rec = play_game(&MapSpec::default_map(), &[fast_cfg()], 4, 3, 200);
        let m = compute_metrics_with(&[rec], 4, Gate::default());
        assert!(!m.rejected, "gate must not reject below min games");
    }

    #[test]
    fn evaluate_pipeline_runs() {
        let cfg = EvalConfig {
            num_players: 4,
            games: 3,
            seed: 99,
            game_seed: 99,
            max_moves: 300,
            configs: vec![fast_cfg()],
            maps: generate_maps(2, 4, 5),
            gate: Gate::default(),
            budgets: vec![],
        };
        let reports = evaluate(cfg);
        assert_eq!(reports.len(), 2);
        for r in &reports {
            assert_eq!(r.metrics.games, 3);
            assert_eq!(r.games_detail.len(), 3);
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
