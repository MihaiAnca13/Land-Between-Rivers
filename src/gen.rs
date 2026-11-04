//! Self-play game generation with a league of opponents.
//!
//! One thread per worker, each running whole games and writing its own replay
//! shard. Shards rather than a shared writer because the hot loop is the search,
//! not the I/O, and a mutex on the append path would serialise 32 threads for no
//! benefit.
//!
//! ## Why a league and not pure self-play
//!
//! Pure self-play can orbit: in a multiplayer game with kingmaking, strategies
//! can cycle A > B > C > A while average strength stays flat
//! (non-transitivity), and the value function only ever sees the state
//! distribution its own current policy reaches (coverage collapse). Mixing
//! opponents attacks both. The default league is half self-play and half the
//! hand-written evaluator agent, and past checkpoints can be added by path.
//!
//! ## Whose moves become training data
//!
//! Only the *learner*'s. A game against the hand-written evaluator is valuable
//! for the positions it creates, but imitating that agent's policy directly
//! would be off-policy imitation of a different search; the value target is the
//! game outcome, which is unbiased either way. So opponents diversify the games
//! and the learner supplies the targets.

use crate::az::{AzAgent, AzConfig, SharedNet};
use crate::features::{self, NFEAT};
use crate::game::{Action, Rng};
use crate::maps::MapSpec;
use crate::replay::{off, ReplayWriter, NACT, REC_FLOATS};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// One member of the league.
#[derive(Clone)]
pub struct AgentSpec {
    pub label: String,
    /// `None` is the hand-written evaluator with no network.
    pub net: Option<SharedNet>,
    /// Blend onto the network; 0 is the evaluator alone.
    pub alpha: f32,
    /// Relative sampling weight when filling seats.
    pub weight: f32,
}

impl AgentSpec {
    pub fn heur() -> Self {
        AgentSpec {
            label: "heur".into(),
            net: None,
            alpha: 0.0,
            weight: 1.0,
        }
    }

    pub fn with_net(label: &str, net: Option<SharedNet>, alpha: f32) -> Self {
        AgentSpec {
            label: label.into(),
            net,
            alpha,
            weight: 1.0,
        }
    }

    fn cfg(&self, base: &AzConfig) -> AzConfig {
        AzConfig {
            alpha_policy: self.alpha,
            alpha_value: self.alpha,
            ..*base
        }
    }
}

pub struct GenConfig {
    pub games: u32,
    pub players: u8,
    /// Search settings shared by every seat; the per-agent alpha overrides
    /// `alpha_policy`/`alpha_value`.
    pub az: AzConfig,
    pub seed: u64,
    /// Positions sampled with temperature > 0, in plies.
    pub explore_plies: u32,
    pub max_moves: u32,
    /// The agent being trained. Only its plies are recorded.
    pub learner: AgentSpec,
    /// Everything else the seats can be filled from.
    pub opponents: Vec<AgentSpec>,
    /// How many of the seats the learner takes (1..=players).
    pub learner_seats: u8,
    /// Record 1 in every `record_stride` learner plies as a training row. Default
    /// 1 = record every ply (the original behaviour). Larger strides give more
    /// distinct positions per gradient step at the cost of breaking the
    /// immediate value-target signal between adjacent plies. Empirical sweet
    /// spot is 3–5 for AlphaZero-style games; we default to 1 to preserve the
    /// existing data distribution.
    pub record_stride: u32,
    /// Playout cap randomisation (KataGo): each ply gets the full `az.sims`
    /// search with this probability and is recorded; otherwise it gets a cheap
    /// `fast_sims` search with no noise and is not recorded. 1.0 = off.
    pub full_search_prob: f32,
    pub fast_sims: u32,
    /// Board every game is played on. One net per map, so one map per run.
    pub map: MapSpec,
}

impl Default for GenConfig {
    fn default() -> Self {
        GenConfig {
            games: 100,
            players: 4,
            az: AzConfig::default(),
            seed: 1,
            explore_plies: 24,
            max_moves: 900,
            learner: AgentSpec::heur(),
            opponents: vec![AgentSpec::heur()],
            learner_seats: 2,
            record_stride: 1,
            full_search_prob: 0.25,
            fast_sims: 50,
            map: MapSpec::default_map(),
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct GenStats {
    pub records: u64,
    pub games: u64,
    pub scores: [f64; 4],
    pub moves: f64,
    pub bytes: u64,
    /// Mean search value of the learner's positions, as a sanity signal.
    pub search_value: f64,
    /// Total `Action::ReplaceTile` (R12: "swap tiles") across all games.
    pub swaps: u64,
    /// Total `Action::BuildMonument` (built, not declined).
    pub monuments_built: u64,
    /// Total `Action::TakeTreasure`.
    pub treasures_taken: u64,
}

fn sample_opponent(opps: &[AgentSpec], r: f32) -> usize {
    let total: f32 = opps.iter().map(|o| o.weight.max(0.0)).sum();
    if total <= 0.0 {
        return 0;
    }
    let mut acc = 0.0;
    let target = r * total;
    for (i, o) in opps.iter().enumerate() {
        acc += o.weight.max(0.0);
        if target <= acc {
            return i;
        }
    }
    opps.len() - 1
}

/// Play one game, returning every *learner* ply's training sample.
fn play_game(
    cfg: &GenConfig,
    seed: u64,
    game_index: u32,
) -> Option<(Vec<u8>, u32, Vec<[f32; REC_FLOATS]>, f64, u64, u64, u64)> {
    let mut state = cfg.map.start_game(cfg.players, seed);

    let np = cfg.players as usize;
    // Seat assignment. The learner takes `learner_seats` seats, chosen from the
    // game seed so a re-run reproduces the same league fixtures.
    let mut pick_rng = Rng::new(seed ^ 0xA5A5_1234);
    let mut learner_seats = vec![false; np];
    let n_learner = (cfg.learner_seats as usize).clamp(1, np);
    let mut placed = 0;
    while placed < n_learner {
        let s = pick_rng.below(np as u64) as usize;
        if !learner_seats[s] {
            learner_seats[s] = true;
            placed += 1;
        }
    }

    // One agent per seat: each keeps its own retained subtree, which is both
    // correct and what makes the tree survive between a seat's two actions.
    let mut agents: Vec<AzAgent> = (0..np)
        .map(|i| {
            let spec = if learner_seats[i] {
                &cfg.learner
            } else {
                &cfg.opponents[sample_opponent(
                    &cfg.opponents,
                    pick_rng.below(1_000_000) as f32 / 1_000_000.0,
                )]
            };
            AzAgent::new(
                spec.cfg(&cfg.az),
                spec.net.as_ref().map(|n| (**n).clone()),
                seed ^ (0x9E37_79B9u64.wrapping_mul(i as u64 + 1)),
            )
        })
        .collect();

    let mut swaps: u64 = 0;
    let mut monuments_built: u64 = 0;
    let mut treasures_taken: u64 = 0;

    let mut f = [0f32; NFEAT];
    struct Sample {
        feats: [f32; NFEAT],
        slots: Vec<[usize; 4]>,
        pol: Vec<f32>,
        search_value: [f32; 4],
        to_play: u8,
    }
    let mut samples: Vec<Sample> = Vec::new();
    let mut plies = 0u32;
    let mut learner_plies = 0u32;
    let mut sv_sum = 0f64;
    let stride = cfg.record_stride.max(1);

    while !state.state.is_empty() && plies < cfg.max_moves {
        let seat = match state.next_player().index() {
            Some(s) => s,
            None => break,
        };
        agents[seat].cfg.temperature = if plies < cfg.explore_plies { 1.0 } else { 0.0 };
        let full = cfg.full_search_prob >= 1.0
            || (pick_rng.below(1_000_000) as f32) < cfg.full_search_prob * 1_000_000.0;
        agents[seat].cfg.sims = if full { cfg.az.sims } else { cfg.fast_sims.min(cfg.az.sims) };
        agents[seat].cfg.dirichlet_eps = if full { cfg.az.dirichlet_eps } else { 0.0 };
        let r = match agents[seat].search(&state) {
            Some(r) => r,
            None => break,
        };

        // Forced moves (one legal action) carry no policy signal.
        if learner_seats[seat] && full && r.root_actions.len() > 1 {
            // Record this position only every `record_stride` learner plies.
            // Stride == 1 is the original behaviour (record every ply). Larger
            // strides drop adjacent near-duplicate states; the first learner ply
            // is always kept so the value-head TD bootstrap has a starting row.
            let is_learner_record = learner_plies == 0 || learner_plies % stride == 0;
            if is_learner_record {
                features::extract(&state, &mut f);
                // Keep the highest-visit moves; the tail carries no training signal.
                let mut order: Vec<usize> = (0..r.root_actions.len()).collect();
                order.sort_by(|&a, &b| {
                    r.target[b]
                        .partial_cmp(&r.target[a])
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let take = order.len().min(NACT);
                let mut slots = Vec::with_capacity(take);
                let mut pol = Vec::with_capacity(take);
                for &i in order.iter().take(take) {
                    let idx = features::slot_indices(&features::slot_of(&r.root_actions[i]));
                    slots.push([idx.kind, idx.poscol, idx.kindcol, idx.mag]);
                    pol.push(r.target[i]);
                }
                let sum: f32 = pol.iter().sum();
                if sum > 0.0 {
                    for p in pol.iter_mut() {
                        *p /= sum;
                    }
                }
                sv_sum += r.value[seat] as f64;
                samples.push(Sample {
                    feats: f,
                    slots,
                    pol,
                    search_value: r.value,
                    to_play: seat as u8,
                });
            }
            learner_plies += 1;
        }

        match r.action {
            Action::ReplaceTile(_) => swaps += 1,
            Action::BuildMonument(_) => monuments_built += 1,
            Action::TakeTreasure(_) => treasures_taken += 1,
            _ => {}
        }
        if state.process(r.action).is_err() {
            break;
        }
        plies += 1;
    }

    if samples.is_empty() {
        return None;
    }

    // Value targets. Utility is a graded squash of the seat's final score against
    // the field mean rather than a 0/1 win flag: with four seats a win flag is a
    // quarter of the signal and almost constant until the endgame, whereas the
    // margin the game is actually scored on moves from the first turn.
    let scores: Vec<u8> = (0..np)
        .map(|i| state.players.0[i].calculate_score())
        .collect();
    let mean = scores.iter().map(|s| *s as f32).sum::<f32>() / scores.len() as f32;
    let top = *scores.iter().max().unwrap_or(&0);
    let n_top = scores.iter().filter(|s| **s == top).count();

    let mut recs = Vec::with_capacity(samples.len());
    for s in samples.iter() {
        let mut r = [0f32; REC_FLOATS];
        r[off::FEAT..off::FEAT + NFEAT].copy_from_slice(&s.feats);
        for (j, sl) in s.slots.iter().enumerate() {
            for k in 0..4 {
                r[off::SLOT + j * 4 + k] = sl[k] as f32;
            }
        }
        r[off::POLICY..off::POLICY + s.slots.len()].copy_from_slice(&s.pol);
        for p in 0..np {
            r[off::VALUE + p] = 0.5 + 0.5 * ((scores[p] as f32 - mean) / 4.0).tanh();
            r[off::WIN + p] = if scores[p] == top {
                1.0 / n_top as f32
            } else {
                0.0
            };
        }
        r[off::SEARCH_VALUE..off::SEARCH_VALUE + 4].copy_from_slice(&s.search_value);
        r[off::OWN_SCORE] = (scores[s.to_play as usize] as f32 / 20.0).min(1.0);
        r[off::TO_PLAY] = s.to_play as f32;
        r[off::N_ACTIONS] = s.slots.len() as f32;
        r[off::GAME_LEN] = plies as f32;
        r[off::GAME_INDEX] = game_index as f32;
        recs.push(r);
    }

    let n = samples.len() as f64;
    Some((scores, plies, recs, sv_sum / n, swaps, monuments_built, treasures_taken))
}

/// Generate `games` games across all available cores, returning the merged
/// replay path.
pub fn generate(
    cfg: &GenConfig,
    workers: usize,
    out_path: &str,
) -> std::io::Result<(String, GenStats)> {
    let base = out_path.to_string();
    let shards: Vec<String> = (0..workers).map(|w| format!("{base}.shard{w}")).collect();
    let done = AtomicU64::new(0);
    let stats = Mutex::new(GenStats::default());

    std::thread::scope(|scope| {
        for (w, path) in shards.iter().enumerate() {
            let stats = &stats;
            let done = &done;
            scope.spawn(move || {
                let mut wtr = ReplayWriter::create(path).expect("replay shard");
                let mut local = GenStats::default();
                let games_per = cfg.games.div_ceil(workers as u32);
                for g in 0..games_per {
                    let gi = w as u32 * games_per + g;
                    if gi >= cfg.games {
                        break;
                    }
                    let seed = cfg
                        .seed
                        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                        .wrapping_add(gi as u64);
                    if let Some((scores, plies, recs, sv, swaps, monuments, treasures)) =
                        play_game(cfg, seed, gi)
                    {
                        for r in recs.iter() {
                            wtr.write(r).expect("replay write");
                        }
                        local.games += 1;
                        local.records += recs.len() as u64;
                        local.moves += plies as f64;
                        local.search_value += sv;
                        local.swaps += swaps;
                        local.monuments_built += monuments;
                        local.treasures_taken += treasures;
                        for (i, s) in scores.iter().enumerate().take(4) {
                            local.scores[i] += *s as f64;
                        }
                    }
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if n % 25 == 0 || n as u32 == cfg.games {
                        eprint!("\rself-play {n}/{} games", cfg.games);
                        let _ = std::io::Write::flush(&mut std::io::stderr());
                    }
                }
                local.records = wtr.finish().expect("replay flush") as u64;
                let mut s = stats.lock().unwrap();
                s.games += local.games;
                s.records += local.records;
                s.moves += local.moves;
                s.search_value += local.search_value;
                s.swaps += local.swaps;
                s.monuments_built += local.monuments_built;
                s.treasures_taken += local.treasures_taken;
                for i in 0..4 {
                    s.scores[i] += local.scores[i];
                }
            });
        }
    });
    eprintln!();

    let mut st = stats.into_inner().unwrap();
    if st.games > 0 {
        st.moves /= st.games as f64;
        st.search_value /= st.games as f64;
        for i in 0..4 {
            st.scores[i] /= st.games as f64;
        }
    }
    let merged = merge_shards(&shards, out_path)?;
    st.bytes = std::fs::metadata(&merged)?.len();
    Ok((merged, st))
}

fn merge_shards(shards: &[String], out_path: &str) -> std::io::Result<String> {
    use std::io::Write;
    let tmp = format!("{out_path}.tmp");
    let mut w = std::fs::File::create(&tmp)?;
    let mut header_written = false;
    for s in shards {
        let Ok(data) = std::fs::read(s) else { continue };
        let Some(nl) = data.iter().position(|b| *b == b'\n').map(|p| p + 1) else {
            continue;
        };
        if !header_written {
            w.write_all(&data[..nl])?;
            header_written = true;
        }
        w.write_all(&data[nl..])?;
        let _ = std::fs::remove_file(s);
    }
    w.flush()?;
    std::fs::rename(&tmp, out_path)?;
    Ok(out_path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_match_record_size() {
        assert_eq!(off::END, REC_FLOATS);
        assert_eq!(off::CHECK, 0);
    }

    #[test]
    fn weighted_sampling_respects_weights() {
        let opps = [
            AgentSpec {
                weight: 3.0,
                ..AgentSpec::heur()
            },
            AgentSpec {
                weight: 1.0,
                ..AgentSpec::heur()
            },
        ];
        let mut first = 0;
        for i in 0..1000 {
            if sample_opponent(&opps, i as f32 / 1000.0) == 0 {
                first += 1;
            }
        }
        assert!((700..=800).contains(&first), "expected ~750, got {first}");
    }
}
