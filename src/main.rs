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
    solver::{Evaluator, TigrisAndEuphrates},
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
        "play" => visualizer::play(TnEGame::new()),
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
                 \x20         head-to-head [--games G --sims K --depth D --seed S --time-ms MS]\n\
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
    let sims = arg_u64(args, "--sims", 100) as u32;
    let depth = arg_u64(args, "--depth", 2) as u8;
    let seed = arg_u64(args, "--seed", 42);
    let max_moves = arg_u64(args, "--max-moves", 600) as u32;
    let time_ms = arg_u64(args, "--time-ms", 0);
    let max_depth = arg_u64(args, "--max-depth", 64) as u32;
    let max_children = arg_u64(args, "--max-children", 28) as usize;
    let which = arg_str(args, "--opponent", "negamax");
    let opponent = if which == "random" {
        arena::Opponent::Random
    } else {
        arena::Opponent::Negamax { depth }
    };

    println!(
        "head-to-head: PUCT(sims={sims}, depth={max_depth}, children={max_children}) vs {which}(depth={depth}); games={games} seed={seed}"
    );
    let cfg = puct::PuctConfig {
        sims,
        max_depth,
        max_children,
        max_time_ms: if time_ms > 0 { Some(time_ms) } else { None },
        ..Default::default()
    };
    let r = arena::head_to_head_2p(
        &maps::MapSpec::default_map(),
        games,
        cfg,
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
