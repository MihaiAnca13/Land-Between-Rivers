#![allow(dead_code)]
#![allow(unused_imports)]

use game::Action;
use game::Leader;
use game::Movement;
use game::Pos;
use game::TileType;
use history::HistoryBuffer;
use minimax::perft;
use minimax::Game;
use minimax::MCTSOptions;
use minimax::MonteCarloTreeSearch;
use minimax::Negamax;
use minimax::Random;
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
mod arena;
mod eval;
mod maps;
mod puct;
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
            let sims = arg_u64(&args, "--sims", 800) as u32;
            let seed = arg_u64(&args, "--seed", 7);
            let game = maps::MapSpec::default_map().start_game(players, seed);
            println!(
                "play: {players}p, you are seat {}, {} sims/agent, seed {seed}",
                seat, sims
            );
            visualizer::play_against(game, Player::from_index(seat as usize), sims);
        }
        "selfplay" => {
            // Visual self-play when launched from the game build with no flags;
            // headless otherwise.
            #[cfg(feature = "game")]
            {
                if !args.iter().any(|a| a.starts_with("--")) {
                    visualizer::play_self_play(TnEGame::new());
                    return;
                }
            }
            cmd_selfplay(&args);
        }
        "arena" => cmd_selfplay(&args),
        "eval-maps" => cmd_eval_maps(&args),
        "head-to-head" => cmd_head_to_head(&args),
        "seat-bias" => cmd_seat_bias(&args),
        "diag" => cmd_diag(&args),
        "eval-fit" => cmd_eval_fit(&args),
        "arena4" => cmd_arena4(&args),
        "tune" => cmd_tune(&args),
        #[cfg(feature = "game")]
        "view" => {
            let path = args.get(2).cloned().expect("no path");
            view_history_json(&path);
        }
        #[cfg(feature = "game")]
        "view_custom" => view_custom(),
        "test" => test_play(),
        "perft" => test_perft(),
        _ => {
            eprintln!(
                "usage: tigris-and-euphrates <command>\n\
                 commands: selfplay [--players N --games G --seed S --sims K --depth-cap D --time-ms MS --random-maps]\n\
                 \x20         head-to-head [--games G --sims K --depth D --seed S --time-ms MS --max-depth D --max-children K --scale X --shallow-depth N --opponent negamax|random]\n\
                 \x20         eval-maps [--maps M --games G --players N --seed S --sims K --stage STAGE --gate-margin X --min-games N --budgets a,b,c --time-ms MS --include-default --out FILE]\n\
                 \x20         test | perft | play | view"
            );
            std::process::exit(2);
        }
    }
}

// ---------------------------------------------------------------------------
// Argument helpers
// ---------------------------------------------------------------------------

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

    let map = if random_maps {
        maps::generate_maps(1, players, seed)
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

    let cfg = arena::AgentConfig {
        sims,
        depth_cap,
        max_time_ms: if time_ms > 0 { Some(time_ms) } else { None },
        ..Default::default()
    };
    let records = arena::evaluate_map(&map, &[cfg], players, games, seed, max_moves);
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
    println!("win rate by seat: {:?}", &metrics.win_rate_by_seat[..players as usize]);
    println!("avg score by seat: {:?}", &metrics.avg_score_by_seat[..players as usize]);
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
    let opp_engine = arg_str(args, "--opponent", "negamax") == "engine";
    let opponent = if which == "random" {
        arena::Opponent::Random
    } else if opp_engine {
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
    let seats_arg = arg_str(args, "--seats", "random,puct:400:6:100,puct:400:6:100,puct:400:6:100");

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
                    parts.get(i).and_then(|v| v.parse::<u32>().ok()).unwrap_or(d)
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
        };
        println!("  seat {i}: {d}");
    }
    let res = arena::arena_4p(&maps::MapSpec::default_map(), games, &agents, seed, max_moves);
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
        let s = arena::arena_4p(
            &maps::MapSpec::default_map(),
            games,
            &[cand, base, cand, base],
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

    println!("\nbest delta = {best_score:+.3}\n{}", eval::leaf_weights_literal(&best));
    if !out.is_empty() {
        let _ = std::fs::write(&out, eval::leaf_weights_literal(&best));
        println!("wrote {out}");
    }
}

// ---------------------------------------------------------------------------
// Procedural map evaluation pipeline (AC-4, PRD 004 §5–§8)
// ---------------------------------------------------------------------------

fn cmd_eval_maps(args: &[String]) {
    let players = arg_u64(args, "--players", 4).clamp(2, 4) as u8;
    let maps_count = arg_u64(args, "--maps", 10) as usize;
    let seed = arg_u64(args, "--seed", 42);
    let sims = arg_u64(args, "--sims", 100) as u32;
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let stage = arg_str(args, "--stage", "screening");
    let out = arg_str(args, "--out", "");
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

    let default_games = match stage.as_str() {
        "screening" => 40,
        "evaluation" => 200,
        "validation" => 1000,
        _ => 40,
    };
    let games = arg_u64(args, "--games", default_games) as u32;

    // E14: validation uses fresh game seeds, never those used earlier.
    let game_seed = if stage == "validation" {
        seed ^ 0x5EED_C0DE_D00D
    } else {
        seed
    };

    println!(
        "eval-maps: stage={} maps={} games/map={} players={} sims={} seed={} game_seed={}",
        stage, maps_count, games, players, sims, seed, game_seed
    );

    let mut specs = maps::generate_maps(maps_count, players, seed);
    if args.iter().any(|a| a == "--include-default") {
        specs.insert(0, maps::MapSpec::default_map());
    }

    let configs = vec![arena::AgentConfig {
        sims,
        max_time_ms: if time_ms > 0 { Some(time_ms) } else { None },
        ..Default::default()
    }];

    let cfg = arena::EvalConfig {
        num_players: players,
        games,
        seed,
        game_seed,
        max_moves,
        configs,
        maps: specs,
        gate: arena::Gate {
            margin,
            min_games,
            ..Default::default()
        },
        budgets,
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
