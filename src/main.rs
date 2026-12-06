use game::Action;
use game::Leader;
use game::Pos;
use game::TileType;
use history::GameDump;
use history::HistoryBuffer;
use minimax::perft;
use minimax::Game;
use minimax::Negamax;
use minimax::Strategy;

use crate::game::Player;
use crate::{
    game::TnEGame,
    solver::{EngineWeights, Evaluator, TigrisAndEuphrates},
};

pub mod game;
mod history;
mod solver;
// AI / map-evaluation modules (shared with the library target).
pub mod arena;
pub mod az;
pub mod eval;
pub mod features;
pub mod gen;
pub mod lbr;
pub mod maps;
pub mod mapsearch;
pub mod nn;
pub mod puct;
pub mod replay;
#[cfg(feature = "game")]
mod visualizer;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = args.get(1).map(String::as_str).unwrap_or("");

    match arg {
        #[cfg(feature = "game")]
        "play" => {
            let players = arg_u64(&args, "--players", 4).clamp(2, 4) as u8;
            let seat = arg_u64(&args, "--seat", 1) as u8;
            let sims = arg_u64(&args, "--sims", 4000) as u32;
            // A fixed default seed here made every launch the identical game —
            // same opening hands, same draws, every time. Determinism is still
            // available by passing --seed, which is what you want for a bug
            // report and never what you want for "deal me a new game".
            let seed = arg_u64_opt(&args, "--seed").unwrap_or_else(fresh_seed);
            // Default the trained network to `runs/best.bin` if it exists and
            // the user did not pass --net. Ladder data: alpha=0.7 with the
            // trained net beats the heuristic at sims≥400; alpha=1.0 is too
            // aggressive (the MSE-fit value head shrinks sibling differences
            // and the search loses contrast). Pass --alpha to override.
            let user_net = args.iter().any(|a| a == "--net");
            let net_path = if user_net {
                arg_str(&args, "--net", "")
            } else {
                let cand = "runs/best.bin".to_string();
                if std::path::Path::new(&cand).exists() {
                    cand
                } else {
                    String::new()
                }
            };
            let alpha = if args.iter().any(|a| a == "--alpha") {
                arg_f32(&args, "--alpha", 0.0)
            } else if net_path.is_empty() {
                0.0
            } else {
                0.7
            };
            let net = load_net_or_die(&net_path).map(|n| (*n).clone());
            let priors = match arg_priors(&args, "--priors") {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(2);
                }
            };
            let mut cfg = visualizer::default_cfg(sims, alpha);
            // Wire `--parallel` here too: in self-play we already pass it; in
            // interactive play the original `play` path read only `sims`/`alpha`
            // and ran single-threaded. With sims=4000 single-threaded is
            // noticeably slow, so honour the flag when set.
            cfg.parallel = arg_u64(&args, "--parallel", 1) as usize;
            if let Some(pw) = priors {
                cfg.prior_weights = pw;
            }
            let map_name = arg_str(&args, "--map", "default");
            let Some(map) = maps::builtin_map(&map_name) else {
                eprintln!(
                    "unknown map '{map_name}'. Available: {}",
                    maps::builtin_maps()
                        .iter()
                        .map(|m| m.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                std::process::exit(2);
            };
            let mut game = map.start_game(players, seed);
            if args.iter().any(|a| a == "--finish-round") {
                game.finish_round = true;
            }
            // Print the seat's *name*, not the index: `--seat 1` is Player2, and
            // a banner reading "you are seat 1" while the board says Player2 is
            // how you end up in a war unsure which side you are on.
            let me = Player::from_index(seat as usize);
            println!(
                "play: {players}p on map '{}', you are {me:?} (--seat {seat} is a 0-based index), \
                 {sims} sims/agent, seed {seed}, alpha={alpha}, net={}",
                map.name,
                if net.is_some() {
                    net_path.as_str()
                } else {
                    "(none)"
                }
            );
            visualizer::play_against(game, me, cfg, net, seed, map.name.clone());
        }
        "selfplay" => {
            // Visual self-play when launched from the game build with no flags;
            // headless otherwise.
            #[cfg(feature = "game")]
            {
                if !args.iter().any(|a| a.starts_with("--")) {
                    // 4-player, not `TnEGame::new()`: the rulebook is "a game
                    // for 3 to 4 players", and the 2-player default also hid the
                    // seats whose leader pieces used to be missing entirely.
                    visualizer::play_self_play(
                        maps::MapSpec::default_map().start_game(4, fresh_seed()),
                    );
                    return;
                }
            }
            cmd_selfplay(&args);
        }
        "arena" => cmd_selfplay(&args),
        "eval-maps" => cmd_eval_maps(&args),
        "search-maps" => cmd_search_maps(&args),
        "maps" => {
            for m in maps::builtin_maps() {
                let g = m.geometry();
                println!(
                    "{:<11} {}x{}  rivers {}  temples {}  slots {}  geometry {:.2}",
                    m.name,
                    m.width,
                    m.height,
                    g.river_components,
                    g.temple_count,
                    g.leader_slots,
                    g.score(4)
                );
            }
        }
        "head-to-head" => cmd_head_to_head(&args),
        "seat-bias" => cmd_seat_bias(&args),
        "diag" => cmd_diag(&args),
        "eval-fit" => cmd_eval_fit(&args),
        "arena4" => cmd_arena4(&args),
        "tune" => cmd_tune(&args),
        "gen" => cmd_gen(&args),
        "nnladder" => cmd_nnladder(&args),
        "nnbench" => cmd_nnbench(&args),
        "lbr-move" => cmd_lbr_move(&args),
        "lbr-serve" => cmd_lbr_serve(&args),
        #[cfg(feature = "game")]
        "view" => {
            let path = args.get(2).cloned().expect("no path");
            view_history_json(&path);
        }
        #[cfg(feature = "game")]
        "view_custom" => view_custom(),
        "inspect" => {
            let path = args.get(2).cloned().expect("usage: inspect <dump.json>");
            inspect_dump(&path);
        }
        "why" => {
            let path = args.get(2).cloned().expect("usage: why <dump.json>");
            cmd_why(&path, &args);
        }
        "test" => test_play(),
        "perft" => test_perft(),
        _ => {
            eprintln!(
                "usage: tigris-and-euphrates <command>\n\
                 commands:\n\
                 \x20  selfplay | arena [--players N --games G --seed S --sims K --depth-cap D --time-ms MS --random-maps]\n\
                 \x20  head-to-head [--games G --sims K --depth D --seed S --time-ms MS --max-depth D --max-children K --scale X --shallow-depth N --opponent negamax|random]\n\
                 \x20  eval-maps [--maps M --games G --players N --seed S --sims K --stage STAGE --gate-margin X --min-games N --budgets a,b,c --time-ms MS --include-default --out FILE]\n\
                 \x20  search-maps [--iters N --players N --seed S --top N --show --out FILE]\n\
                 \x20  maps\n\
                 \x20  play [--players N --seat S --sims K --seed S --net PATH --alpha A --priors k=v,...]\n\
                 \x20  gen [--games G --sims K --depth D --alpha A --pool LIST --out FILE]\n\
                 \x20  nnladder [--games G --net PATH --net-b PATH --seats SPEC]\n\
                 \x20  nnbench [--net PATH --sims K --depth D --trace]\n\
                 \x20  lbr-move (JSON request on stdin) | lbr-serve [--host H --port P --sims K --alpha A --net PATH]\n\
                 \x20  inspect FILE | why FILE [--sims K --alpha A --parallel N]\n\
                 \x20  tune | diag | eval-fit | seat-bias | arena4\n\
                 \x20  test | perft | view FILE | view_custom"
            );
            std::process::exit(2);
        }
    }
}

// ---------------------------------------------------------------------------
// Argument helpers
// ---------------------------------------------------------------------------

/// A seed that differs between launches, for the interactive commands.
///
/// Not a cryptographic source and not meant to be: the only requirement is that
/// two launches do not deal the same game.
fn fresh_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    nanos.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (std::process::id() as u64).rotate_left(32)
}

#[cfg(feature = "game")]
fn arg_u64_opt(args: &[String], key: &str) -> Option<u64> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
}

fn arg_u64(args: &[String], key: &str, default: u64) -> u64 {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn arg_str(args: &[String], key: &str, default: &str) -> String {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| default.to_string())
}

fn arg_f64(args: &[String], key: &str, default: f64) -> f64 {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn arg_f32(args: &[String], key: &str, default: f32) -> f32 {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Parse `--priors k1=v1,k2=v2,...`. None when the flag is absent.
#[cfg(feature = "game")]
fn arg_priors(args: &[String], key: &str) -> Result<Option<eval::PriorWeights>, String> {
    match args.iter().position(|a| a == key) {
        None => Ok(None),
        Some(i) => match args.get(i + 1) {
            None => Err(format!("{key} requires a value")),
            Some(s) => eval::PriorWeights::parse_overrides(s).map(Some),
        },
    }
}

// ---------------------------------------------------------------------------
// Headless self-play (AC-3)
// ---------------------------------------------------------------------------

fn cmd_selfplay(args: &[String]) {
    let players = arg_u64(args, "--players", 4).clamp(2, 4) as u8;
    let games = arg_u64(args, "--games", 20) as u32;
    let seed = arg_u64(args, "--seed", 42);
    let sims = arg_u64(args, "--sims", 100) as u32;
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let depth_cap = arg_u64(args, "--depth-cap", 0) as u32;
    let time_ms = arg_u64(args, "--time-ms", 0);
    let random_maps = args.iter().any(|a| a == "--random-maps");

    let map_name = arg_str(args, "--map", "");
    let map = if !map_name.is_empty() {
        match maps::builtin_map(&map_name) {
            Some(m) => m,
            None => {
                eprintln!(
                    "unknown map '{map_name}'. Available: {}",
                    maps::builtin_maps()
                        .iter()
                        .map(|m| m.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                return;
            }
        }
    } else if random_maps {
        maps::generate_maps(1, seed)
            .into_iter()
            .next()
            .unwrap_or_else(maps::MapSpec::default_map)
    } else {
        maps::MapSpec::default_map()
    };

    println!(
        "self-play: map={} players={} games={} sims={} seed={}",
        map.name, players, games, sims, seed
    );

    let cfg = puct::PuctConfig {
        sims,
        depth_cap,
        max_time_ms: if time_ms > 0 { Some(time_ms) } else { None },
        ..Default::default()
    };
    let agents = vec![arena::Agent4p::Puct(cfg)];
    let finish_round = args.iter().any(|a| a == "--finish-round");
    let records = arena::evaluate_map(
        &map,
        &agents,
        players,
        games,
        seed,
        max_moves,
        true,
        finish_round,
    );
    let metrics = arena::compute_metrics(&records, players);

    for (i, s) in records.iter().enumerate() {
        println!(
            "game {:>3}: moves={:>4} winner_seat={:?} scores={:?} conflicts={}",
            i + 1,
            s.moves,
            s.winner_seat,
            &s.scores[..players as usize],
            s.conflicts
        );
    }
    println!();
    println!(
        "win rate by seat: {:?}",
        &metrics.win_rate_by_seat[..players as usize]
    );
    println!(
        "avg score by seat: {:?}",
        &metrics.avg_score_by_seat[..players as usize]
    );
    println!(
        "avg moves={:.1} conflict_rate={:.2} monument_rate={:.2} runaway_rate={:.2}",
        metrics.avg_moves, metrics.conflict_rate, metrics.monument_rate, metrics.runaway_rate
    );
    println!(
        "fairness={:.3} quality={:.3} total={:.3} rejected={}",
        metrics.fairness_score, metrics.quality_score, metrics.total_score, metrics.rejected
    );
}

// ---------------------------------------------------------------------------
// Head-to-head strength harness (AC-5)
// ---------------------------------------------------------------------------

fn cmd_head_to_head(args: &[String]) {
    let games = arg_u64(args, "--games", 20) as u32;
    let sims = arg_u64(args, "--sims", 400) as u32;
    let depth = arg_u64(args, "--depth", 2) as u8;
    let seed = arg_u64(args, "--seed", 42);
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let time_ms = arg_u64(args, "--time-ms", 0);
    let max_depth = arg_u64(args, "--max-depth", 6) as u32;
    let max_children = arg_u64(args, "--max-children", 100) as usize;
    let which = arg_str(args, "--opponent", "negamax");
    let opponent = if which == "random" {
        arena::Opponent::Random
    } else if which == "engine" {
        arena::Opponent::Engine {
            depth,
            time_ms: arg_u64(args, "--opp-time-ms", 0),
        }
    } else {
        arena::Opponent::Negamax { depth }
    };
    let agent = arg_str(args, "--agent", "puct");
    let engine_depth = arg_u64(args, "--engine-depth", 4) as u8;
    let engine_time = arg_u64(args, "--engine-time-ms", 0);
    let shallow_depth = if args.iter().any(|a| a == "--shallow-priors") {
        Some(u32::MAX)
    } else {
        args.iter()
            .position(|a| a == "--shallow-depth")
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse::<u32>().ok())
    };
    let value_scale = args
        .iter()
        .position(|a| a == "--scale")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(100.0);

    let cfg = puct::PuctConfig {
        sims,
        max_depth,
        max_children,
        max_time_ms: if time_ms > 0 { Some(time_ms) } else { None },
        shallow_depth,
        value_scale,
        ..Default::default()
    };
    let a_kind = if agent == "engine" {
        arena::AgentA::Engine {
            depth: engine_depth,
            time_ms: engine_time,
            weights: EngineWeights {
                base: arg_f32(args, "--w-base", 1.0),
                weak_tiles: arg_f32(args, "--w-weak", 0.0),
                temples: arg_f32(args, "--w-temples", 0.0),
                kingdom: arg_f32(args, "--w-kingdom", 0.0),
                treasure: arg_f32(args, "--w-treasure", 0.0),
                monument: arg_f32(args, "--w-monument", 0.0),
                modern: arg_f32(args, "--w-modern", 0.0),
            },
        }
    } else {
        arena::AgentA::Puct(cfg)
    };
    println!(
        "head-to-head: agent={agent} vs {which}; games={games} seed={seed} \
         (puct: sims={sims}, depth={max_depth}, children={max_children}, shallow_depth={shallow_depth:?}, scale={value_scale}; \
         engine: depth={engine_depth}, time_ms={engine_time}; opponent depth={depth})"
    );
    let r = arena::head_to_head_agent(
        &maps::MapSpec::default_map(),
        games,
        a_kind,
        opponent,
        seed,
        max_moves,
    );
    println!("{}", r.summary());
}

fn cmd_seat_bias(args: &[String]) {
    let players = arg_u64(args, "--players", 4).clamp(2, 4) as u8;
    let games = arg_u64(args, "--games", 200) as u32;
    let seed = arg_u64(args, "--seed", 7);
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let recs = arena::random_selfplay(
        &maps::MapSpec::default_map(),
        players,
        games,
        seed,
        max_moves,
        false,
    );
    let m = arena::compute_metrics(&recs, players);
    println!(
        "random-agent seat bias ({}p, {} games): win/seat={:?} starter={:.3} chi2={:.1} rejected={}",
        players,
        games,
        &m.win_rate_by_seat[..players as usize],
        m.starter_win_rate,
        m.seat_chi2,
        m.rejected
    );
}

fn cmd_diag(args: &[String]) {
    let sims = arg_u64(args, "--sims", 100) as u32;
    let seed = arg_u64(args, "--seed", 7);
    let players = arg_u64(args, "--players", 2).clamp(2, 4) as u8;
    let state = maps::MapSpec::default_map().start_game(players, 12345);
    let mut agent = puct::Puct::new(
        puct::PuctConfig {
            sims,
            ..Default::default()
        },
        seed,
    );
    println!(
        "diag: players={} sims={} next={:?} action={:?}",
        players,
        sims,
        state.next_player(),
        state.next_action()
    );
    let top = agent.root_debug(&state, 12);
    for (a, visits, q, p) in top {
        println!("  q={:.3} visits={:>3} prior={:.3}  {:?}", q, visits, p, a);
    }
    println!("report: {:?}", agent.report());
}

fn cmd_eval_fit(args: &[String]) {
    let games = arg_u64(args, "--games", 60) as u32;
    let seed = arg_u64(args, "--seed", 7);
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let fits = arena::eval_fit(games, seed, max_moves, &arena::default_eval_candidates());
    print!("{}", arena::eval_fit_summary(&fits, games));
}

/// 4-player strength ladder. `puct:<sims>:<depth>:<children>` per seat, or
/// `random`; defaults fill any seats not listed.
fn cmd_arena4(args: &[String]) {
    let games = arg_u64(args, "--games", 40) as u32;
    let seed = arg_u64(args, "--seed", 7);
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let seats_arg = arg_str(
        args,
        "--seats",
        "random,puct:400:6:100,puct:400:6:100,puct:400:6:100",
    );

    let agents: Vec<arena::Agent4p> = seats_arg
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let s = s.trim();
            if s == "random" {
                arena::Agent4p::Random
            } else if let Some(rest) = s.strip_prefix("puct") {
                let parts: Vec<&str> = rest.trim_start_matches(':').split(':').collect();
                let n = |i: usize, d: u32| {
                    parts
                        .get(i)
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(d)
                };
                // Optional 5th field selects the leaf evaluator:
                // `incumbent` (default) or `tuned`.
                let leaf = match parts.get(3).map(|s| s.trim()) {
                    Some("tuned") => Some(eval::TUNED),
                    _ => None,
                };
                arena::Agent4p::Puct(puct::PuctConfig {
                    sims: n(0, 400),
                    max_depth: n(1, 6),
                    max_children: n(2, 100) as usize,
                    leaf_weights: leaf,
                    // 5th field: rollout length in plies (0 = static leaf eval).
                    depth_cap: n(4, 0),
                    ..Default::default()
                })
            } else {
                panic!("unknown seat spec: {s}");
            }
        })
        .collect();

    println!(
        "arena4: games={} seats={} seed={}",
        games,
        agents.len(),
        seed
    );
    for (i, a) in agents.iter().enumerate() {
        let d = match a {
            arena::Agent4p::Puct(c) => format!(
                "sims={} depth={} children={}",
                c.sims, c.max_depth, c.max_children
            ),
            arena::Agent4p::Random => "random".into(),
            arena::Agent4p::Az { cfg, net } => format!(
                "az(sims={},depth={},child={},alpha={:.2},{})",
                cfg.sims,
                cfg.max_depth,
                cfg.max_children,
                cfg.alpha_value,
                if net.is_some() { "net" } else { "heur" }
            ),
        };
        println!("  seat {i}: {d}");
    }
    let res = arena::arena_4p(
        &maps::MapSpec::default_map(),
        games,
        &agents,
        seed,
        max_moves,
    );
    print!("{}", arena::arena_4p_summary(&res));
}

/// Coordinate descent over the leaf-evaluation coefficients.
///
/// The objective is deliberately *playing strength* in 4p, not correlation with
/// the final score: an evaluator can order positions well and still be useless
/// to a search, so anything weaker than a real match is the wrong yardstick.
fn cmd_tune(args: &[String]) {
    use crate::eval::{leaf_get, leaf_set, LeafField, LeafWeights};
    let games = arg_u64(args, "--games", 16) as u32;
    let passes = arg_u64(args, "--passes", 2) as usize;
    let seed = arg_u64(args, "--seed", 7);
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let sims = arg_u64(args, "--sims", 150) as u32;
    let depth = arg_u64(args, "--depth", 4) as u32;
    let children = arg_u64(args, "--children", 40) as usize;
    let only = arg_str(args, "--only", "");
    // Below this, a "win" is indistinguishable from seed noise: at 12 games the
    // objective swings by more than a point on a pure re-run, so accepting the
    // best of four noisy trials walks the weights away from the optimum.
    let min_gain = arg_f64(args, "--min-gain", 0.35);
    let out = arg_str(args, "--out", "");

    let base_cfg = puct::PuctConfig {
        sims,
        max_depth: depth,
        max_children: children,
        ..Default::default()
    };

    // Candidate holds two of the four seats and the incumbent holds the other
    // two, so every measurement is a paired, seat-balanced comparison against
    // the current weights on the *same* games.
    let objective = |w: &LeafWeights| -> f64 {
        let cand = arena::Agent4p::Puct(puct::PuctConfig {
            leaf_weights: Some(*w),
            ..base_cfg
        });
        let base = arena::Agent4p::Puct(base_cfg);
        let seats = [cand.clone(), base.clone(), cand, base];
        let s = arena::arena_4p(
            &maps::MapSpec::default_map(),
            games,
            &seats,
            seed,
            max_moves,
        );
        (s[0].avg_score + s[2].avg_score) / 2.0 - (s[1].avg_score + s[3].avg_score) / 2.0
    };

    let mut best = LeafWeights::default();
    let mut best_score = objective(&best);
    println!("baseline score delta = {best_score:+.3} (per game, 4p)");

    let fields: Vec<LeafField> = if only.trim().is_empty() {
        LeafField::all()
    } else {
        LeafField::all()
            .into_iter()
            .filter(|f| only.split(',').any(|o| o.trim() == f.name()))
            .collect()
    };

    for pass in 0..passes {
        let mut improved = false;
        for f in fields.iter().copied() {
            let cur = leaf_get(&best, f);
            let mut local_best = cur;
            for mult in [0.6f32, 1.7, 0.3, 2.5] {
                let mut trial = best;
                let v = (cur * mult).max(0.0);
                if (v - cur).abs() < 1e-6 {
                    continue;
                }
                leaf_set(&mut trial, f, v);
                let sc = objective(&trial);
                let mark = if sc > best_score + 1e-9 { " *" } else { "" };
                println!(
                    "  pass {pass} {:<18} {:>8.2} -> {:>8.2}  delta {:+.3}{mark}",
                    f.name(),
                    cur,
                    v,
                    sc
                );
                if sc > best_score + min_gain {
                    best_score = sc;
                    local_best = v;
                }
            }
            if (local_best - cur).abs() > 1e-6 {
                leaf_set(&mut best, f, local_best);
                improved = true;
                println!("  -> accepted {} = {local_best}", f.name());
            }
        }
        if !improved {
            println!("pass {pass}: no improvement, stopping");
            break;
        }
    }

    println!(
        "\nbest delta = {best_score:+.3}\n{}",
        eval::leaf_weights_literal(&best)
    );
    if !out.is_empty() {
        let _ = std::fs::write(&out, eval::leaf_weights_literal(&best));
        println!("wrote {out}");
    }
}

// ---------------------------------------------------------------------------
// Neural-agent pipeline: self-play data, strength ladder, search benchmark
// ---------------------------------------------------------------------------

/// Default network for the live LBR service, matching the interactive `play`
/// path: `runs/best.bin` when it exists.
fn default_lbr_net() -> String {
    let candidate = "runs/best.bin".to_string();
    if std::path::Path::new(&candidate).exists() {
        candidate
    } else {
        String::new()
    }
}

/// One LBR decision from a JSON request on stdin (used by tests and by hand).
fn cmd_lbr_move(args: &[String]) {
    use std::io::Read;

    let sims = arg_u64(args, "--sims", 400) as u32;
    let alpha = arg_f32(args, "--alpha", 0.7);
    let net = load_net_or_die(&arg_str(args, "--net", &default_lbr_net()));

    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("cannot read stdin: {error}");
        std::process::exit(2);
    }
    let request: serde_json::Value = match serde_json::from_str(&input) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("bad request JSON: {error}");
            std::process::exit(2);
        }
    };
    match lbr::choose_move_json(&request, sims, alpha, net.as_deref(), fresh_seed()) {
        Ok(action) => println!("{}", serde_json::json!({"action": action})),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// Long-running HTTP service: `POST /move` with `{state, seat}`.
fn cmd_lbr_serve(args: &[String]) {
    let host = arg_str(args, "--host", "127.0.0.1");
    let port = arg_u64(args, "--port", 8731) as u16;
    let sims = arg_u64(args, "--sims", 400) as u32;
    let alpha = arg_f32(args, "--alpha", 0.7);
    let net = lbr::load_net(&arg_str(args, "--net", &default_lbr_net()));
    lbr::serve(&host, port, sims, alpha, net);
}

fn load_net_or_die(path: &str) -> Option<az::SharedNet> {
    if path.is_empty() {
        return None;
    }
    match az::load_net(path) {
        Ok(n) => Some(n),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// `gen` — play self-play games and write a replay file for the trainer.
fn cmd_gen(args: &[String]) {
    let games = arg_u64(args, "--games", 256) as u32;
    let players = arg_u64(args, "--players", 4).clamp(2, 4) as u8;
    let sims = arg_u64(args, "--sims", 200) as u32;
    let seed = arg_u64(args, "--seed", 1);
    let alpha = arg_f32(args, "--alpha", 1.0);
    let depth = arg_u64(args, "--depth", 12) as u32;
    let children = arg_u64(args, "--children", 48) as usize;
    let out = arg_str(args, "--out", "replay.bin");
    let threads = arg_u64(args, "--threads", 0) as usize;
    let net = load_net_or_die(&arg_str(args, "--net", ""));
    let learner_seats = arg_u64(args, "--learner-seats", 2) as u8;

    // The learner is the checkpoint being trained; its plies are the only ones
    // recorded. Opponents only shape the games.
    let learner = gen::AgentSpec::with_net("learner", net.clone(), alpha);

    // `--pool` is a comma list of opponents: `self` (the learner's own net),
    // `heur` (the hand-written evaluator agent), or a path to a past checkpoint.
    // Any entry may carry `=alpha`. Repeating an entry up-weights it.
    let pool_arg = arg_str(args, "--pool", "self,heur");
    let mut opponents: Vec<gen::AgentSpec> = Vec::new();
    for tok in pool_arg
        .split(',')
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
    {
        let (name, a) = match tok.split_once('=') {
            Some((n, v)) => (n.trim(), v.trim().parse::<f32>().ok()),
            None => (tok, None),
        };
        let spec = match name {
            "self" => gen::AgentSpec::with_net("self", net.clone(), a.unwrap_or(alpha)),
            "heur" => {
                let mut h = gen::AgentSpec::heur();
                h.alpha = a.unwrap_or(0.0);
                h
            }
            path => {
                let Some(n) = load_net_or_die(path) else {
                    eprintln!("pool entry {path} did not load; skipping");
                    continue;
                };
                gen::AgentSpec::with_net(path, Some(n), a.unwrap_or(1.0))
            }
        };
        opponents.push(spec);
    }
    if opponents.is_empty() {
        opponents.push(gen::AgentSpec::heur());
    }

    let cfg = gen::GenConfig {
        games,
        players,
        az: az::AzConfig {
            sims,
            max_depth: depth,
            max_children: children,
            dirichlet_alpha: arg_f32(args, "--dirichlet-alpha", 0.3),
            dirichlet_eps: arg_f32(args, "--dirichlet-eps", 0.25),
            parallel: arg_u64(args, "--parallel", 1) as usize,
            ..az::AzConfig::default()
        },
        seed,
        explore_plies: arg_u64(args, "--explore-plies", 24) as u32,
        max_moves: arg_u64(args, "--max-moves", 900) as u32,
        learner,
        opponents,
        learner_seats,
        record_stride: arg_u64(args, "--record-stride", 1) as u32,
        full_search_prob: arg_f32(args, "--full-search-prob", 0.25),
        fast_sims: arg_u64(args, "--fast-sims", (sims / 8) as u64) as u32,
        map: {
            let name = arg_str(args, "--map", "default");
            maps::builtin_map(&name).unwrap_or_else(|| {
                eprintln!("unknown map '{name}'");
                std::process::exit(2);
            })
        },
    };
    let workers = if threads > 0 {
        threads
    } else {
        arena::worker_threads(games)
    };
    let pool_desc: Vec<String> = cfg
        .opponents
        .iter()
        .map(|o| format!("{}@{:.2}", o.label, o.alpha))
        .collect();
    println!(
        "gen: {} games, {}p, sims={}, depth={}, children={}, learner_alpha={:.2} x{} seats, \
         pool=[{}], workers={} -> {out}",
        games,
        players,
        sims,
        depth,
        children,
        alpha,
        learner_seats,
        pool_desc.join(" "),
        workers
    );
    let t = std::time::Instant::now();
    let (path, st) = gen::generate(&cfg, workers, &out).expect("gen");
    let g = st.games.max(1) as f64;
    println!(
        "wrote {path}\n  games={} records={} ({:.1} MB) avg_moves={:.1} mean_score={:?} \
         learner_search_value={:.3}\n  swaps={} monuments_built={} treasures_taken={} \
         (per-game: swaps={:.1} monuments={:.2} treasures={:.1})\n  in {:.1}s ({:.2}s/game)",
        st.games,
        st.records,
        st.bytes as f64 / 1e6,
        st.moves,
        &st.scores,
        st.search_value,
        st.swaps,
        st.monuments_built,
        st.treasures_taken,
        st.swaps as f64 / g,
        st.monuments_built as f64 / g,
        st.treasures_taken as f64 / g,
        t.elapsed().as_secs_f64(),
        t.elapsed().as_secs_f64() / g
    );
}

/// Parse `--seats` into agents. One shared grammar for `nnladder` and
/// `eval-maps`:
///
/// `random`
/// `az|heur:<sims>:<alpha>:<depth>:<children>:<descend>:<value_alpha>:<source>:<gain>:<attack_odds>:<hide_hands>:<horizon_through_conflicts>`
/// `puct:<sims>:<depth>:<children>`
fn parse_seat_agents(
    seats_arg: &str,
    sims: u32,
    alpha: f32,
    depth: u32,
    children: usize,
    descend: bool,
    net: &Option<az::SharedNet>,
    net_b: &Option<az::SharedNet>,
) -> Vec<arena::Agent4p> {
    let azcfg = |sims: u32, alpha: f32, depth: u32, children: usize, descend: bool| az::AzConfig {
        sims,
        alpha_policy: alpha,
        alpha_value: alpha,
        max_depth: depth,
        max_children: children,
        dirichlet_alpha: 0.0,
        dirichlet_eps: 0.0,
        descend_to_horizon: descend,
        ..az::AzConfig::default()
    };
    seats_arg
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let s = s.trim();
            let n = |i: usize, d: u32| {
                s.split(':')
                    .nth(i)
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(d)
            };
            if s == "random" {
                arena::Agent4p::Random
            } else if s.starts_with("az") || s.starts_with("heur") {
                // `az` uses the primary network, `azb` the one given by --net-b.
                let kind2 = if s.starts_with("azb") {
                    Some(net_b)
                } else if s.starts_with("az") {
                    Some(net)
                } else {
                    None
                };
                let a = s
                    .split(':')
                    .nth(2)
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(alpha);
                let f = |i: usize| s.split(':').nth(i).map(|v| v.trim().to_string());
                let desc = f(5).map(|v| v != "0" && v != "no").unwrap_or(descend);
                let av = f(6).and_then(|v| v.parse::<f32>().ok()).unwrap_or(a);
                let src = match f(7).as_deref() {
                    Some("1") | Some("win") => az::ValueSource::Win,
                    _ => az::ValueSource::Utility,
                };
                let gain = f(8).and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
                let mut cfg = azcfg(
                    n(1, sims),
                    if kind2.is_some() { a } else { 0.0 },
                    n(3, depth),
                    n(4, children as u32) as usize,
                    desc,
                );
                if kind2.is_some() {
                    cfg.alpha_value = av;
                }
                cfg.value_source = src;
                cfg.value_gain = gain;
                if let Some(x) = f(9).and_then(|v| v.parse::<f32>().ok()) {
                    cfg.prior_weights.attack_odds = x;
                }
                if let Some(v) = f(10) {
                    cfg.hide_hands = v != "0" && v != "no";
                }
                if let Some(v) = f(11) {
                    cfg.horizon_through_conflicts = v != "0" && v != "no";
                }
                arena::Agent4p::Az {
                    cfg,
                    net: kind2.and_then(|o| o.clone()),
                }
            } else if let Some(rest) = s.strip_prefix("puct") {
                let parts: Vec<&str> = rest.trim_start_matches(':').split(':').collect();
                let n = |i: usize, d: u32| {
                    parts
                        .get(i)
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(d)
                };
                arena::Agent4p::Puct(puct::PuctConfig {
                    sims: n(0, sims),
                    max_depth: n(1, 6),
                    max_children: n(2, 100) as usize,
                    ..puct::PuctConfig::default()
                })
            } else {
                panic!("unknown seat spec: {s}");
            }
        })
        .collect()
}

/// `nnladder` — 4p strength ladder over network and heuristic agents.
///
/// This is the only measurement that decides whether training helped. Every
/// other signal (loss curves, self-play scores) is invariant under a change
/// that made the agent worse.
fn cmd_nnladder(args: &[String]) {
    let games = arg_u64(args, "--games", 200) as u32;
    let seed = arg_u64(args, "--seed", 7);
    let max_moves = arg_u64(args, "--max-moves", 900) as u32;
    let net = load_net_or_die(&arg_str(args, "--net", ""));
    // A second weight file, so one command can answer "did training help?" with
    // both checkpoints on the board at once instead of two runs whose seat
    // assignments differ.
    let net_b = load_net_or_die(&arg_str(args, "--net-b", ""));
    let sims = arg_u64(args, "--sims", 200) as u32;
    let alpha = arg_f32(args, "--alpha", 1.0);
    let depth = arg_u64(args, "--depth", 12) as u32;
    let children = arg_u64(args, "--children", 48) as usize;
    let descend = !args.iter().any(|a| a == "--no-descend");
    let seats_arg = arg_str(args, "--seats", "heur:400,az:400,az:400,az:400");
    let map_name = arg_str(args, "--map", "default");
    let map = maps::builtin_map(&map_name).unwrap_or_else(|| {
        eprintln!("unknown map '{map_name}'");
        std::process::exit(2);
    });
    println!(
        "seat spec: az|heur:<sims>:<alpha>:<depth>:<children>, puct:<sims>:<depth>:<children>"
    );
    let agents: Vec<arena::Agent4p> = parse_seat_agents(
        &seats_arg, sims, alpha, depth, children, descend, &net, &net_b,
    );
    if agents.len() == 2 {
        // Two seat specs = paired gate: A,B,A,B and B,A,B,A on the same setups.
        let t = std::time::Instant::now();
        let (edge, hw, wshare) =
            arena::paired_gate(&map, games, &agents[0], &agents[1], seed, max_moves);
        println!(
            "gate: {} setups x2  A-B score edge {:+.3} ± {:.3} (95%)  A win share {:.1}%  {}  ({:.1}s)",
            games, edge, hw, 100.0 * wshare,
            if edge - hw > 0.0 { "A BETTER" } else if edge + hw < 0.0 { "B BETTER" } else { "inconclusive" },
            t.elapsed().as_secs_f64()
        );
        return;
    }
    println!(
        "nnladder: games={} seed={} net={}",
        games,
        seed,
        if net.is_some() { "yes" } else { "no" }
    );
    let t = std::time::Instant::now();
    let res = arena::arena_4p(&map, games, &agents, seed, max_moves);
    print!("{}", arena::arena_4p_summary(&res));
    println!("({:.1}s)", t.elapsed().as_secs_f64());
}

/// `nnbench` — where the search's time goes, and whether the network is the
/// bottleneck. Run before tuning sim budgets, never after.
fn cmd_nnbench(args: &[String]) {
    let sims = arg_u64(args, "--sims", 400) as u32;
    let depth = arg_u64(args, "--depth", 12) as u32;
    let children = arg_u64(args, "--children", 48) as usize;
    let alpha = arg_f32(args, "--alpha", 1.0);
    let net = load_net_or_die(&arg_str(args, "--net", ""));
    let players = arg_u64(args, "--players", 4).clamp(2, 4) as u8;
    let n_nets = arg_u64(args, "--nets", 2000);

    let mut cfg = az::AzConfig {
        sims,
        alpha_policy: alpha,
        alpha_value: alpha,
        max_depth: depth,
        max_children: children,
        ..az::AzConfig::default()
    };
    cfg.dirichlet_alpha = 0.0;
    cfg.dirichlet_eps = 0.0;
    let mut agent = az::AzAgent::new(cfg, net.as_ref().map(|n| (**n).clone()), 7);

    // Single network evaluations.
    if let Some(n) = agent.net.as_ref() {
        let g = maps::MapSpec::default_map().start_game(players, 5);
        let mut f = [0f32; features::NFEAT];
        features::extract(&g, &mut f);
        let mut s = nn::Scratch::default();
        let t = std::time::Instant::now();
        let mut acc = 0f32;
        for _ in 0..n_nets {
            let o = n.forward(&f, &mut s);
            acc += o.utility[0];
        }
        std::hint::black_box(acc);
        println!(
            "net forward: {:.1} us  (n={n_nets})",
            t.elapsed().as_secs_f64() * 1e6 / n_nets as f64
        );
    } else {
        println!("net forward: no --net given, skipping");
    }

    // Feature extraction.
    {
        let g = maps::MapSpec::default_map().start_game(players, 5);
        let mut f = [0f32; features::NFEAT];
        let t = std::time::Instant::now();
        for _ in 0..2000 {
            features::extract(&g, &mut f);
        }
        std::hint::black_box(f[0]);
        println!(
            "features::extract: {:.1} us",
            t.elapsed().as_secs_f64() * 1e6 / 2000.0
        );
    }

    // Whole-move search, a few moves into a real game so the tree is not empty.
    {
        let mut game = maps::MapSpec::default_map().start_game(players, 5);
        let mut moves = 0;
        let t = std::time::Instant::now();
        let n_moves = 12;
        while moves < n_moves && !game.state.is_empty() {
            if args.iter().any(|a| a == "--trace") {
                println!("  ply {moves}: identity={:016x}", game.identity_hash());
            }
            if let Some(r) = agent.search(&game) {
                if game.process(r.action).is_err() {
                    break;
                }
                moves += 1;
            } else {
                break;
            }
        }
        let d = t.elapsed();
        println!(
            "search: {:.1} ms/move, {:.1} us/sim at sims={sims} (alpha={alpha}, depth={depth}, children={children})",
            d.as_secs_f64() * 1e3 / n_moves as f64,
            d.as_secs_f64() * 1e6 / (n_moves as f64 * sims as f64)
        );
        println!(
            "reuse: {}/{} searches kept a subtree",
            agent.reuse_hits, agent.searches
        );
        if args.iter().any(|a| a == "--trace") {
            let g = maps::MapSpec::default_map().start_game(players, 5);
            let actions = puct::legal_actions(&g);
            println!("opening position: {} legal actions", actions.len());
            // Network output straight from Rust, so a Python/Rust tensor-order
            // mismatch cannot hide behind the search.
            if let Some(n) = agent.net.as_ref() {
                let mut f = [0f32; features::NFEAT];
                features::extract(&g, &mut f);
                let mut s = nn::Scratch::default();
                let o = n.forward(&f, &mut s);
                println!(
                    "  net utility {:?}",
                    o.utility.map(|v| (v * 1000.0).round() / 1000.0)
                );
                println!(
                    "  net win     {:?}",
                    o.win.map(|v| (v * 1000.0).round() / 1000.0)
                );
                println!("  net own_score {:.3}", o.own_score);
                let mut scored: Vec<(f32, &game::Action)> = actions
                    .iter()
                    .map(|a| (features::slot_logit(o.policy, &features::slot_of(a)), a))
                    .collect();
                scored.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap());
                println!("  top 6 by network policy logit:");
                for (l, a) in scored.iter().take(6) {
                    println!("      {:>7.3}  {:?}", l, a);
                }
                println!("  worst by network policy logit:");
                for (l, a) in scored.iter().rev().take(3) {
                    println!("      {:>7.3}  {:?}", l, a);
                }
            }
            let w = eval::prior_weights(&g, &actions, &eval::PriorWeights::default());
            let mut hs: Vec<(f32, &game::Action)> =
                actions.iter().zip(w.iter()).map(|(a, v)| (*v, a)).collect();
            hs.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap());
            println!("  top 6 by hand-written prior:");
            for (v, a) in hs.iter().take(6) {
                println!("      {:>7.3}  {:?}", v, a);
            }
            let mut a2 = az::AzAgent::new(
                az::AzConfig { sims: 200, ..cfg },
                net.as_ref().map(|n| (**n).clone()),
                3,
            );
            if let Some(r) = a2.search(&g) {
                let mut ord: Vec<usize> = (0..r.root_actions.len()).collect();
                ord.sort_by(|&i, &j| r.visits[j].cmp(&r.visits[i]));
                println!("  search root, top 5 by visits:");
                for &i in ord.iter().take(5) {
                    println!("      {:>4} visits  {:?}", r.visits[i], r.root_actions[i]);
                }
            }
        }
        println!(
            "expansions/search: {:.2}   leaf evals/search: {:.2}",
            az::EXPANSIONS.load(std::sync::atomic::Ordering::Relaxed) as f64 / n_moves as f64,
            az::LEAF_EVALS.load(std::sync::atomic::Ordering::Relaxed) as f64 / n_moves as f64
        );
    }
}

// ---------------------------------------------------------------------------
// Procedural map evaluation pipeline (AC-4, PRD 004 §5–§8)
// ---------------------------------------------------------------------------

/// MAP-Elites over static map geometry (PLAN X3). Cheap: no games are played.
fn cmd_search_maps(args: &[String]) {
    let iterations = arg_u64(args, "--iters", 20_000) as usize;
    let players = arg_u64(args, "--players", 4).clamp(2, 4) as u8;
    let seed = arg_u64(args, "--seed", 1);
    let out = arg_str(args, "--out", "");
    let top = arg_u64(args, "--top", 10) as usize;

    println!(
        "search-maps: MAP-Elites iters={} players={} seed={}",
        iterations, players, seed
    );
    let t = std::time::Instant::now();
    let elites = mapsearch::search(iterations, players, seed);
    println!(
        "{} elites ({:.1}s)",
        elites.len(),
        t.elapsed().as_secs_f64()
    );
    for e in elites.iter().take(top) {
        println!("  {}", mapsearch::describe(e));
    }
    if args.iter().any(|a| a == "--show") {
        for e in elites.iter().take(3) {
            print_map(&e.map);
        }
    }
    if !out.is_empty() {
        match serde_json::to_string_pretty(&elites) {
            Ok(json) => match std::fs::write(&out, json) {
                Ok(_) => println!("wrote {} elites to {out}", elites.len()),
                Err(e) => eprintln!("failed to write {out}: {e}"),
            },
            Err(e) => eprintln!("failed to serialise elites: {e}"),
        }
    }
}

/// ASCII render: `~` river, `T` temple, `.` land.
fn print_map(spec: &maps::MapSpec) {
    println!(
        "\n{} {}x{} slots={} temples={}",
        spec.name,
        spec.width,
        spec.height,
        spec.opening_leader_slots(),
        spec.temples.count_ones()
    );
    for x in 0..spec.height {
        let mut row = String::with_capacity(spec.width as usize);
        for y in 0..spec.width {
            let p = pos!(x, y);
            if spec.river.get(p) {
                row.push('~');
            } else if spec.temples.get(p) {
                row.push('T');
            } else {
                row.push('.');
            }
        }
        println!("  {row}");
    }
}

fn load_maps(path: &str) -> Vec<maps::MapSpec> {
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!("cannot read maps file {path}");
        return Vec::new();
    };
    if let Ok(v) = serde_json::from_str::<Vec<maps::MapSpec>>(&text) {
        return v;
    }
    // Accept map reports and MAP-Elites output too: both wrap the spec in `map`.
    if let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(&text) {
        return v
            .into_iter()
            .filter_map(|x| {
                let inner = x.get("map").cloned().unwrap_or_else(|| x.clone());
                serde_json::from_value::<maps::MapSpec>(inner).ok()
            })
            .collect();
    }
    eprintln!("{path} is not a JSON array of maps");
    Vec::new()
}

fn cmd_eval_maps(args: &[String]) {
    let players = arg_u64(args, "--players", 4).clamp(2, 4) as u8;
    let maps_count = arg_u64(args, "--maps", 10) as usize;
    let seed = arg_u64(args, "--seed", 42);
    let sims = arg_u64(args, "--sims", 200) as u32;
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let stage = arg_str(args, "--stage", "screening");
    let out = arg_str(args, "--out", "");
    let maps_file = arg_str(args, "--maps-file", "");
    let time_ms = arg_u64(args, "--time-ms", 0);
    let margin = args
        .iter()
        .position(|a| a == "--gate-margin")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.08);
    let min_games = arg_u64(args, "--min-games", 40) as u32;
    let budgets: Vec<u32> = args
        .iter()
        .position(|a| a == "--budgets")
        .and_then(|i| args.get(i + 1))
        .map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_default();
    let net = load_net_or_die(&arg_str(args, "--net", ""));
    let alpha = arg_f32(args, "--alpha", 1.0);
    let depth = arg_u64(args, "--depth", 12) as u32;
    let children = arg_u64(args, "--children", 48) as usize;
    let descend = !args.iter().any(|a| a == "--no-descend");
    let determinizations = arg_u64(args, "--determinizations", 1) as usize;
    let seat_blocks = !args.iter().any(|a| a == "--single-start");
    let show_hands = args.iter().any(|a| a == "--show-hands");
    let finish_round = args.iter().any(|a| a == "--finish-round");

    let default_games = match stage.as_str() {
        "screening" => 40,
        "evaluation" => 200,
        "validation" => 1000,
        _ => 40,
    };
    let raw_games = arg_u64(args, "--games", default_games) as u32;
    // A seat block is `players` games on one tile bag; round up so every
    // starter is played the same number of times.
    let games = if seat_blocks {
        raw_games.div_ceil(players as u32) * players as u32
    } else {
        raw_games
    };

    // E14: validation uses fresh game seeds, never those used earlier.
    let game_seed = if stage == "validation" {
        seed ^ 0x5EED_C0DE_D00D
    } else {
        seed
    };

    let seats_arg = arg_str(args, "--seats", &format!("az:{sims}"));
    let mut agents = parse_seat_agents(
        &seats_arg, sims, alpha, depth, children, descend, &net, &None,
    );
    for a in &mut agents {
        if let arena::Agent4p::Az { cfg, .. } = a {
            cfg.hide_hands = !show_hands;
            cfg.determinizations = determinizations;
            if time_ms > 0 {
                cfg.max_time_ms = Some(time_ms);
            }
        }
    }
    let hidden = agents
        .iter()
        .filter(|a| matches!(a, arena::Agent4p::Az { cfg, .. } if cfg.hide_hands))
        .count();

    let mut specs = if maps_file.is_empty() {
        maps::generate_maps(maps_count, seed)
    } else {
        load_maps(&maps_file)
    };
    if args.iter().any(|a| a == "--include-default") {
        specs.insert(0, maps::MapSpec::default_map());
    }
    if args.iter().any(|a| a == "--include-lopsided") {
        specs.insert(0, maps::lopsided_map(seed));
    }
    if args.iter().any(|a| a == "--include-controls") {
        specs.insert(0, maps::MapSpec::default_map());
        specs.insert(0, maps::lopsided_map(seed));
        specs.insert(
            0,
            maps::generate_maps(1, seed ^ 0x5EED)
                .into_iter()
                .next()
                .unwrap_or_else(maps::MapSpec::default_map),
        );
    }

    println!(
        "eval-maps: stage={} maps={} games/map={} players={} sims={} seed={} game_seed={} \
         seats={} hidden-hands={} seat-blocks={} det={} finish-round={}",
        stage,
        specs.len(),
        games,
        players,
        sims,
        seed,
        game_seed,
        seats_arg,
        hidden,
        seat_blocks,
        determinizations,
        finish_round
    );
    for spec in &specs {
        match spec.is_playable(players) {
            Ok(()) => {}
            Err(e) => println!(
                "  warning: {} is not playable at {}p: {}",
                spec.name, players, e
            ),
        }
    }

    let cfg = arena::EvalConfig {
        num_players: players,
        games,
        game_seed,
        max_moves,
        agents,
        maps: specs,
        gate: arena::Gate {
            margin,
            min_games,
            ..Default::default()
        },
        budgets,
        seat_blocks,
        finish_round,
    };
    let reports = arena::evaluate(cfg);

    print!("{}", arena::summary(&reports));

    if !out.is_empty() {
        match serde_json::to_string_pretty(&reports) {
            Ok(json) => match std::fs::write(&out, json) {
                Ok(_) => println!("\nwrote {} map reports to {}", reports.len(), out),
                Err(e) => eprintln!("failed to write {out}: {e}"),
            },
            Err(e) => eprintln!("failed to serialise reports: {e}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Legacy helpers
// ---------------------------------------------------------------------------

#[cfg(feature = "game")]
pub fn view_custom() {
    let mut game = HistoryBuffer::new();
    game.process(Action::PlaceTile {
        pos: pos!(0, 0),
        tile_type: TileType::Red,
    })
    .unwrap();
    visualizer::history_viewer(game.history);
}

#[cfg(feature = "game")]
pub fn view_history_json(path: &str) {
    let buf = HistoryBuffer::load(path).unwrap();
    visualizer::history_viewer(buf.history);
}

/// Run the shipped agent on a dumped position and explain the root: which
/// actions survived the child cap, their blended priors and their visit counts.
fn cmd_why(path: &str, args: &[String]) {
    let dump = GameDump::load(path).unwrap_or_else(|e| {
        eprintln!("could not load dump {path}: {e}");
        std::process::exit(1);
    });
    let game = &dump.game;
    let sims = arg_u64(args, "--sims", 4000) as u32;
    let alpha = arg_f32(args, "--alpha", 0.7);
    let alpha_policy = arg_f32(args, "--alpha-policy", alpha);
    let alpha_value = arg_f32(args, "--alpha-value", alpha);
    let children = arg_u64(args, "--children", 100) as usize;
    let parallel = arg_u64(args, "--parallel", 1) as usize;
    let hide_hands = !args.iter().any(|a| a == "--show-hands");
    let determinizations = arg_u64(args, "--determinizations", 8) as usize;
    let net_path = arg_str(args, "--net", "runs/best.bin");
    let net = load_net_or_die(&net_path).map(|n| (*n).clone());
    let seed = arg_u64(args, "--agent-seed", 0x5EED);

    let cfg = az::AzConfig {
        sims,
        dirichlet_alpha: 0.0,
        dirichlet_eps: 0.0,
        temperature: 0.0,
        max_depth: 12,
        max_children: children,
        parallel,
        hide_hands,
        determinizations,
        descend_to_horizon: true,
        alpha_policy,
        alpha_value,
        value_source: az::ValueSource::Utility,
        ..az::AzConfig::default()
    };

    let legal = puct::legal_actions(game);
    let actor = game.next_player();
    println!(
        "why: {path}   actor={actor:?}   legal={}   sims={sims} alpha={alpha_policy}/{alpha_value} children={children} deals={determinizations} net={net_path}",
        legal.len()
    );

    // Heuristic-only ranking, before the network is blended in.
    let weights = eval::prior_weights(game, &legal, &eval::PriorWeights::default());
    let mut cats: Vec<(usize, f32)> = legal
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(a, Action::PlaceCatastrophe(_)))
        .map(|(i, _)| (i, weights[i]))
        .collect();
    cats.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    println!("\nheuristic catastrophe ranking ({} squares):", cats.len());
    for (i, w) in cats.iter() {
        println!("  {w:8.3}  {:?}", legal[*i]);
    }
    let first_cat = cats.first().map(|(i, _)| *i);

    let net_for_eval = net.clone();
    let mut agent = az::AzAgent::new(cfg, net, seed);

    // Show the hidden-hand deal the root search will use, next to the real
    // hands, so a determinisation-driven choice is visible.
    {
        let mut probe = game.clone();
        let mut rng = agent.rng;
        probe.rng = game::Rng(rng.next_u64());
        if cfg.hide_hands {
            probe.redeal_hidden(actor, &mut rng);
        }
        println!("\nhidden-hand deal used by the search:");
        for p in [
            Player::Player1,
            Player::Player2,
            Player::Player3,
            Player::Player4,
        ] {
            if p.index()
                .map(|i| i >= game.num_players as usize)
                .unwrap_or(true)
            {
                continue;
            }
            let sampled = probe.players.get(p);
            let real = game.players.get(p);
            println!(
                "  {:?}: sampled R{} B{} G{} K{}   real R{} B{} G{} K{}",
                p,
                sampled.hand_red,
                sampled.hand_blue,
                sampled.hand_green,
                sampled.hand_black,
                real.hand_red,
                real.hand_blue,
                real.hand_green,
                real.hand_black
            );
        }
    }
    let Some(res) = agent.search(game) else {
        println!("search returned no move");
        return;
    };
    println!("search chosen: {:?}", res.action);

    let mut order: Vec<usize> = (0..res.root_actions.len()).collect();
    order.sort_by(|&a, &b| res.visits[b].cmp(&res.visits[a]));
    println!(
        "\nroot children kept ({}), by visits:",
        res.root_actions.len()
    );
    println!("  {:>6} {:>9} {:>7}  action", "visits", "prior", "Q");
    for &i in order.iter().take(40) {
        let n = res.visits[i];
        let q = if n > 0 {
            res.root_w[i][actor.index().unwrap_or(0)] / n as f32
        } else {
            f32::NAN
        };
        println!(
            "  {n:6} {:9.5} {q:7.3}  {:?}",
            res.root_priors[i], res.root_actions[i]
        );
    }

    // Where did the heuristic's preferred catastrophe land?
    if let Some(i) = first_cat {
        let best_cat = legal[i];
        println!(
            "\nheuristic best catastrophe: {:?} (weight {:.3})",
            best_cat, weights[i]
        );
        let kept = res
            .root_actions
            .iter()
            .enumerate()
            .find(|(_, a)| **a == best_cat)
            .map(|(j, _)| j);
        match kept {
            Some(j) => println!(
                "  survived the cap: prior {:.5}, visits {}",
                res.root_priors[j], res.visits[j]
            ),
            None => println!("  did not survive the child cap"),
        }
    }
    let kept_cats: Vec<(usize, f32)> = res
        .root_actions
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(a, Action::PlaceCatastrophe(_)))
        .map(|(j, _)| (j, res.root_priors[j]))
        .collect();
    println!("\ncatastrophes kept in the root tree: {}", kept_cats.len());
    for (j, p) in kept_cats {
        let n = res.visits[j];
        let q = if n > 0 {
            res.root_w[j][actor.index().unwrap_or(0)] / n as f32
        } else {
            f32::NAN
        };
        println!(
            "  prior {:.5} visits {} Q {:.3}  {:?}",
            p, n, q, res.root_actions[j]
        );
    }

    // Immediate leaf value of a few candidate successors, to separate "the
    // position after this move already looks good" from "the search found a
    // good line".
    let evaluator = eval::DomainEvaluator::new();
    let mut scratch = nn::Scratch::default();
    let mut feats = [0.0f32; features::NFEAT];
    let a = cfg.alpha_value.clamp(0.0, 1.0);
    let mut sample: Vec<usize> = order.iter().take(8).copied().collect();
    for (j, _) in res
        .root_actions
        .iter()
        .enumerate()
        .filter(|(_, act)| matches!(act, Action::PlaceCatastrophe(_)))
    {
        if !sample.contains(&j) {
            sample.push(j);
        }
    }
    println!("\nimmediate leaf value of candidate successors (P1):");
    println!("  {:>7} {:>7} {:>7}  action", "blend", "heur", "net");
    for &j in &sample {
        let mut succ = game.clone();
        if succ.process(res.root_actions[j]).is_err() {
            continue;
        }
        let heur = evaluator.utility_vector(&succ)[actor.index().unwrap_or(0)];
        let mut netv = f32::NAN;
        if a > 0.0 {
            if let Some(n) = net_for_eval.as_ref() {
                features::extract(&succ, &mut feats);
                let o = n.forward(&feats, &mut scratch);
                netv = o.utility[actor.index().unwrap_or(0)];
            }
        }
        let blend = if netv.is_nan() {
            heur
        } else {
            a * netv + (1.0 - a) * heur
        };
        println!(
            "  {blend:7.3} {heur:7.3} {netv:7.3}  {:?}",
            res.root_actions[j]
        );
    }

    assert!(res.visits.len() == res.root_actions.len());
}

/// Headless diagnosis of a snapshot written by the in-game `D` key.
///
/// Prints whose decision the engine is waiting on, every legal action for that
/// seat, and the board itself. The decisive line is the legal-action count: a
/// non-Normal pending state whose generator yields nothing, or a Normal state
/// with no placement, is a stuck position and the dump says so outright.
fn inspect_dump(path: &str) {
    let dump = GameDump::load(path).unwrap_or_else(|e| {
        eprintln!("could not load dump {path}: {e}");
        std::process::exit(1);
    });
    let game = &dump.game;

    println!("dump: {path}");
    if !dump.note.is_empty() {
        println!("note: {}", dump.note);
    }
    println!(
        "seats: {}   human: {:?}   self_play: {}",
        game.num_players, dump.human_seat, dump.self_play
    );
    println!(
        "state: {:?}   turn_player: {:?}   next_player: {:?}",
        game.next_state(),
        game.turn_player(),
        game.next_player()
    );
    println!("next_action: {:?}", game.next_action());
    println!(
        "ui: swap_mode={} catastrophe_mode={} pending_support={:?} selected={:?}",
        dump.swap_mode, dump.catastrophe_mode, dump.pending_support, dump.selected
    );
    println!("action_stack: {:?}", game.play_action_stack);
    println!("game state stack: {:?}", game.state);

    let actions = puct::legal_actions(game);
    println!(
        "\nlegal actions for {:?} ({}):",
        game.next_player(),
        actions.len()
    );
    for a in actions.iter().take(60) {
        println!("  {a:?}");
    }
    if actions.is_empty() {
        println!("  *** NO LEGAL ACTION — the position is stuck ***");
    }

    let standings = game.conflict_standings();
    if !standings.is_empty() {
        println!("\nconflicts:");
        for c in standings.iter() {
            println!("  {c:?}");
        }
    }
    println!(
        "internal_conflict: {:?}\nexternal_conflict: {:?}",
        game.internal_conflict, game.external_conflict
    );

    println!("\nhands / scores:");
    for p in [
        Player::Player1,
        Player::Player2,
        Player::Player3,
        Player::Player4,
    ] {
        if p.index()
            .map(|i| i >= game.num_players as usize)
            .unwrap_or(true)
        {
            continue;
        }
        let ps = game.players.get(p);
        println!(
            "  {:?}: hand R{} B{} G{} K{}   score R{} B{} G{} K{} +{} = {}   catastrophes {}",
            p,
            ps.get_hand(TileType::Red),
            ps.get_hand(TileType::Blue),
            ps.get_hand(TileType::Green),
            ps.get_hand(TileType::Black),
            ps.score_red,
            ps.score_blue,
            ps.score_green,
            ps.score_black,
            ps.score_treasure,
            ps.calculate_score(),
            ps.num_catastrophes,
        );
    }

    println!("\nboard (tile then leader; .=empty ~=river):");
    println!("{}", render_board(game));
}

/// A compact text rendering of the board, one character per tile and one per
/// leader, so a snapshot is readable without the window.
fn render_board(game: &TnEGame) -> String {
    let w = game.board.width as usize;
    let h = game.board.height as usize;
    let mut out = String::new();

    out.push_str("   ");
    for y in 0..w {
        out.push_str(&format!("{:>2}", (b'A' + y as u8) as char));
    }
    out.push('\n');

    for x in 0..h {
        out.push_str(&format!("{:>2} ", x + 1));
        for y in 0..w {
            let pos = Pos {
                x: x as u8,
                y: y as u8,
            };
            let tile = match game.board.get_tile_type(pos) {
                TileType::Red => 'R',
                TileType::Blue => 'B',
                TileType::Green => 'G',
                TileType::Black => 'K',
                TileType::Empty => {
                    if game.board.river.get(pos) {
                        '~'
                    } else {
                        '.'
                    }
                }
            };
            let leader = match game.board.get_leader(pos) {
                Leader::Red => 'r',
                Leader::Blue => 'b',
                Leader::Green => 'g',
                Leader::Black => 'k',
                Leader::None => ' ',
            };
            out.push(tile);
            out.push(leader);
        }
        out.push('\n');
    }

    let treasures: Vec<String> = game.board.treasures.iter().map(|p| p.to_string()).collect();
    let monuments: Vec<String> = game
        .monuments
        .iter()
        .map(|m| format!("{:?}@{}", m.monument_type, m.pos_top_left))
        .collect();
    let catastrophes: Vec<String> = game
        .board
        .catastrophes
        .iter()
        .map(|p| p.to_string())
        .collect();
    out.push_str(&format!("treasures: {}\n", treasures.join(" ")));
    out.push_str(&format!("monuments: {}\n", monuments.join(" ")));
    out.push_str(&format!("catastrophes: {}\n", catastrophes.join(" ")));
    out
}

fn test_play() {
    let mut history = HistoryBuffer::new();

    // Depth 4 for stronger AI play (looks 4 plies ahead)
    let mut p1_strat = Negamax::new(Evaluator::default(), 4);
    let mut p2_strat = Negamax::new(Evaluator::default(), 4);

    while TigrisAndEuphrates::get_winner(history.last_mut()).is_none() {
        let curr_player = history.last_mut().next_player();
        let strategy = match curr_player {
            Player::Player1 => &mut p1_strat as &mut dyn Strategy<TigrisAndEuphrates>,
            Player::Player2 => &mut p2_strat as &mut dyn Strategy<TigrisAndEuphrates>,
            _ => unreachable!(),
        };
        match strategy.choose_move(&mut history.last_mut()) {
            Some(m) => {
                println!("{:?}: {:?}", curr_player, &m);
                let ret = history.process(m);
                if ret.is_err() {
                    history.save("out.json").unwrap();
                    ret.unwrap();
                }
            }
            None => {
                println!("move generator didn't generate any moves");
                break;
            }
        }
        println!(
            "[score {}:{}]",
            history.last_mut().players.0[0].calculate_score(),
            history.last_mut().players.0[1].calculate_score()
        );
    }
}

fn test_perft() {
    // Deterministic starting position (fixed seed) so the benchmark is stable.
    let mut state = TnEGame::with_start(2, 0x5EED, Player::Player1);
    perft::<TigrisAndEuphrates>(&mut state, 4, false);
}

#[cfg(test)]
mod seed_tests {
    use super::*;

    /// The interactive commands draw a fresh seed per launch. If this ever
    /// returned a constant, `play` would silently deal the same game every time
    /// again — which is exactly the bug it was added to fix.
    #[test]
    fn fresh_seed_differs_between_launches() {
        let a = fresh_seed();
        let b = fresh_seed();
        assert_ne!(a, b, "fresh_seed must not be constant");
    }
}
