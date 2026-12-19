//! LBR web bindings.
//!
//! The game rules and every transition live in the donor engine (`Match`).
//! This crate only translates the LBR JSON view to and from that engine and
//! exposes it to Django (PyO3) and the browser (Wasm).

pub mod apply;
pub mod convert;
pub mod view;

pub use view::RULES_VERSION;

pub fn current_actor_json(state_json: &str) -> i32 {
    serde_json::from_str::<view::View>(state_json)
        .map(|state| view::current_actor(&state))
        .unwrap_or(-1)
}

#[cfg(feature = "python")]
mod python_bindings;

#[cfg(feature = "wasm")]
mod wasm_bindings;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn game(seats: u8) -> view::View {
        apply::new_game(seats, "default", false, 7, "").unwrap()
    }

    fn act(state: &view::View, seat: i32, action: serde_json::Value) -> view::View {
        apply::apply_actions(state, seat, &[action]).unwrap()
    }

    #[test]
    fn opening_position_has_the_rulebook_counts() {
        let state = game(4);
        assert_eq!(state.tiles.iter().filter(|tile| **tile == 1).count(), 10);
        assert_eq!(state.treasures.iter().filter(|treasure| **treasure).count(), 10);
        assert_eq!(state.players.len(), 4);
        assert!(state.players.iter().all(|player| player.hand.total() == 6));
        assert_eq!(state.active_seat, 0);
        assert_eq!(state.actions_used, 0);
        assert!(state.pending.is_none());
        assert_eq!(state.history[0]["a"], "start");
    }

    #[test]
    fn two_passes_hand_the_turn_to_the_next_seat() {
        let state = game(2);
        let state = apply::apply_actions(&state, 0, &[json!({"type": "pass"}), json!({"type": "pass"})]).unwrap();
        assert_eq!(state.active_seat, 1);
        assert_eq!(state.turn_number, 2);
        assert_eq!(state.actions_used, 0);
        assert_eq!(state.history.last().unwrap()["a"], "refresh");
    }

    #[test]
    fn a_tile_is_legal_and_applies() {
        let state = game(2);
        let colour = ["R", "B", "G", "K"]
            .into_iter()
            .find(|colour| state.players[0].hand.get(colour) > 0)
            .unwrap();
        let cells = apply::legal_cells(&state, 0, "tile", colour).unwrap();
        assert!(!cells.is_empty());
        let pos = cells[0];
        assert_eq!(apply::check(&state, 0, "tile", colour, pos).unwrap(), None);
        let hand = state.players[0].hand.get(colour);
        let next = act(&state, 0, json!({"type": "placeTile", "colour": colour, "pos": pos}));
        assert_eq!(next.players[0].hand.get(colour), hand - 1);
        assert_eq!(next.actions_used, 1);
        assert_eq!(next.history.last().unwrap()["a"], "tile");
        assert_eq!(next.replay.len(), 1);
    }

    #[test]
    fn treasure_history_records_taken_cells() {
        let mut state = game(2);
        state.tiles.fill(0);
        state.treasures.fill(false);
        let cells = [10, 25, 26, 41];
        for cell in cells {
            state.tiles[cell] = 1;
            state.treasures[cell] = true;
        }
        state = act(&state, 0, json!({"type": "placeLeader", "colour": "G", "pos": 9}));
        assert_eq!(state.pending.as_ref().unwrap().kind, "treasure");
        state = act(&state, 0, json!({"type": "treasure", "keep": 41}));
        let row = state.history.iter().find(|row| row["a"] == "treasure").unwrap();
        assert_eq!(row["cells"], json!([10, 25, 26]));
        assert_eq!(row["keep"], 41);
        assert_eq!(row["n"], 3);
        assert!(state.treasures[41]);
    }

    #[test]
    fn leaderless_groups_do_not_block_placement_or_scoring() {
        let cell = |row: usize, col: usize| row * 16 + col;
        let mut state = game(2);
        state.tiles.fill(0);
        state.treasures.fill(false);
        state.tiles[cell(3, 5)] = 1;
        state.tiles[cell(3, 7)] = 1;
        state.players[0].hand.g = 1;
        let pos = cell(3, 6);
        assert_eq!(apply::check(&state, 0, "leader", "G", pos as i32).unwrap(), None);
        assert!(apply::legal_cells(&state, 0, "leader", "G").unwrap().contains(&(pos as i32)));
        let placed = act(&state, 0, json!({"type": "placeLeader", "colour": "G", "pos": pos}));
        assert_eq!(placed.leaders[pos].as_ref().unwrap().c, "G");

        state.leaders[cell(4, 5)] = Some(view::LeaderCell { s: 0, c: "G".into() });
        state.players[0].leaders.g = Some(cell(4, 5) as i32);
        state = act(&state, 0, json!({"type": "placeTile", "colour": "G", "pos": pos}));
        assert_eq!(state.players[0].score.g, 1);
    }

    #[test]
    fn treasure_ties_follow_the_engine_colour_order() {
        let mut state = game(2);
        state.players[0].score = view::Bag { r: 5, b: 9, g: 6, k: 5 };
        state.players[0].treasures = 3;
        let standings = apply::standings(&state).unwrap();
        assert_eq!(standings.rows[0].scores, view::Bag { r: 6, b: 9, g: 7, k: 6 });
    }

    #[test]
    fn standings_compare_each_sphere_from_lowest_up() {
        let mut state = game(3);
        // Seat 0 has more treasures but a weaker second-lowest sphere than seat 1.
        state.players[0].score = view::Bag { r: 4, b: 4, g: 4, k: 4 };
        state.players[0].treasures = 2; // final 4/4/5/5
        state.players[1].score = view::Bag { r: 4, b: 5, g: 5, k: 5 };
        state.players[2].score = view::Bag { r: 3, b: 9, g: 9, k: 9 };
        let standings = apply::standings(&state).unwrap();
        assert_eq!(
            standings.rows.iter().map(|row| row.seat).collect::<Vec<_>>(),
            vec![1, 0, 2]
        );
        assert_eq!(standings.winners, vec![1]);
    }

    #[test]
    fn players_equal_on_all_four_spheres_share_the_victory() {
        let mut state = game(2);
        state.players[0].score = view::Bag { r: 4, b: 5, g: 6, k: 7 };
        state.players[1].score = view::Bag { r: 7, b: 4, g: 5, k: 6 };
        let standings = apply::standings(&state).unwrap();
        assert_eq!(standings.winners, vec![0, 1]);
    }

    #[test]
    fn projection_hides_the_bag_and_other_hands() {
        let state = game(3);
        let projected = view::project(&state, 0, &[0], false);
        assert_eq!(projected.players[0].hand, state.players[0].hand);
        assert_eq!(projected.players[1].hand.total(), 0);
        assert_eq!(projected.players[2].hand.total(), 0);
        assert_eq!(projected.bag.total(), 0);
        assert!(projected.bag_count.unwrap() > 0);
        assert!(projected.seed.is_none());
        assert!(projected.rng.is_none());
        assert!(projected.history[0].get("h").is_none());
    }

    #[test]
    fn a_view_round_trips_through_the_donor() {
        let state = game(2);
        let donor = apply::load_game(&state).unwrap();
        let rebuilt = convert::to_donor(&state, 7).unwrap();
        assert_eq!(donor.board, rebuilt.board);
        assert_eq!(donor.players, rebuilt.players);
        assert_eq!(donor.bag, rebuilt.bag);
        assert_eq!(donor.prompt_stack, rebuilt.prompt_stack);
        assert_eq!(donor.state, rebuilt.state);
    }

    #[test]
    fn conflict_standing_counts_the_tiles_in_each_kingdom() {
        let cell = |row: usize, col: usize| row * 16 + col;
        let mut state = view::View::empty(2, "default", false);
        // Left kingdom: one temple next to the leader. Right kingdom: two,
        // plus a temple in a separate kingdom that must not count.
        state.tiles[cell(0, 10)] = 1;
        state.tiles[cell(1, 8)] = 1;
        state.tiles[cell(1, 7)] = 1;
        state.tiles[cell(2, 5)] = 1;
        state.leaders[cell(0, 9)] = Some(view::LeaderCell { s: 0, c: "R".into() });
        state.leaders[cell(1, 6)] = Some(view::LeaderCell { s: 1, c: "R".into() });
        state.unification = cell(1, 9) as i32;
        state.war = Some(view::WarView {
            at: cell(1, 9) as i32,
            placed_colour: "R".into(),
            conflicts: vec![view::ConflictView {
                colour: "R".into(),
                attacker: 0,
                attacker_pos: cell(0, 9) as i32,
                defender: 1,
                defender_pos: cell(1, 6) as i32,
                attacker_support: 0,
                defender_support: 0,
                attacker_sent: false,
                defender_sent: false,
            }],
        });
        let pending = view::PendingView {
            kind: "warSupport".into(),
            seat: 0,
            colour: Some("R".into()),
            ..Default::default()
        };
        let standing = view::conflict_standing(&state, &pending).unwrap();
        assert_eq!(standing["attackerBase"], 1);
        assert_eq!(standing["defenderBase"], 2);
        assert_eq!(standing["leaderColour"], "R");
    }

    #[test]
    fn a_revolt_reports_its_leader_colour_and_adjacent_temples() {
        let cell = |row: usize, col: usize| row * 16 + col;
        let mut state = view::View::empty(2, "default", false);
        state.tiles[cell(0, 10)] = 1;
        state.tiles[cell(1, 8)] = 1;
        state.leaders[cell(0, 9)] = Some(view::LeaderCell { s: 0, c: "G".into() });
        state.leaders[cell(1, 7)] = Some(view::LeaderCell { s: 1, c: "G".into() });
        state.revolt = Some(view::ConflictView {
            colour: "G".into(),
            attacker: 0,
            attacker_pos: cell(0, 9) as i32,
            defender: 1,
            defender_pos: cell(1, 7) as i32,
            attacker_support: 0,
            defender_support: 0,
            attacker_sent: false,
            defender_sent: false,
        });
        let pending = view::PendingView {
            kind: "revoltSupport".into(),
            seat: 0,
            colour: Some("R".into()),
            ..Default::default()
        };
        let standing = view::conflict_standing(&state, &pending).unwrap();
        assert_eq!(standing["colour"], "R");
        assert_eq!(standing["leaderColour"], "G");
        assert_eq!(standing["attackerBase"], 1);
        assert_eq!(standing["defenderBase"], 1);
    }

    #[test]
    fn replay_has_one_position_per_history_row() {
        let state = game(2);
        let state = apply::apply_actions(&state, 0, &[json!({"type": "pass"}), json!({"type": "pass"})]).unwrap();
        let (positions, history) = apply::replay_positions(&state, 0, &[0], false).unwrap();
        assert_eq!(positions.len(), history.len());
        assert_eq!(positions.len(), state.history.len());
    }
}

#[cfg(test)]
mod random_play {
    use super::*;
    use lbr::puct::legal_actions;

    #[test]
    fn view_only_play_tracks_the_engine_through_pending_decisions() {
        let mut state = apply::new_game(4, "default", false, 19, "").unwrap();
        let mut browser = state.clone();
        let mut pending_kinds = std::collections::HashSet::new();
        let mut turns = 0;
        for step in 0..400 {
            let game = apply::load_game(&state).unwrap();
            if game.state.is_empty() {
                break;
            }
            let actions = legal_actions(&game);
            if actions.is_empty() {
                break;
            }
            let lbr = if let Some(pending) = &state.pending {
                match pending.kind.as_str() {
                    "treasure" => serde_json::json!({
                        "type": "treasure",
                        "keep": pending.keep_options[0],
                    }),
                    "warOrder" => {
                        let war = state.war.as_ref().unwrap();
                        serde_json::json!({
                            "type": "warOrder",
                            "colour": war.conflicts[0].colour,
                        })
                    }
                    "warSupport" | "revoltSupport" => {
                        serde_json::json!({"type": "support", "count": 0})
                    }
                    "monument" => serde_json::json!({"type": "monument", "build": null}),
                    other => panic!("unexpected pending kind {other}"),
                }
            } else {
                let action = &actions[(step * 7) % actions.len()];
                convert::donor_action_to_lbr(&game, action).unwrap()
            };
            let seat = super::view::current_actor(&state);
            let with_engine = apply::apply_actions(&state, seat, &[lbr.clone()]).unwrap();
            let without_engine = apply::apply_actions(&browser, seat, &[lbr.clone()]).unwrap();

            assert_eq!(with_engine.tiles, without_engine.tiles, "step {step} tiles");
            assert_eq!(with_engine.leaders, without_engine.leaders, "step {step} leaders");
            assert_eq!(with_engine.treasures, without_engine.treasures, "step {step} treasures");
            assert_eq!(with_engine.players, without_engine.players, "step {step} players");
            assert_eq!(with_engine.bag, without_engine.bag, "step {step} bag");
            assert_eq!(with_engine.pending, without_engine.pending, "step {step} pending");
            assert_eq!(with_engine.war, without_engine.war, "step {step} war");
            assert_eq!(with_engine.revolt, without_engine.revolt, "step {step} revolt");
            assert_eq!(with_engine.actions_used, without_engine.actions_used, "step {step} actions");
            assert_eq!(with_engine.active_seat, without_engine.active_seat, "step {step} active");
            if let Some(pending) = &with_engine.pending {
                pending_kinds.insert(pending.kind.clone());
            }
            if with_engine.turn_number != state.turn_number {
                turns += 1;
            }
            state = with_engine;
            browser = without_engine;
        }
        println!("pending kinds: {pending_kinds:?}");
        assert!(!pending_kinds.is_empty(), "the random line never hit a pending decision");
        assert!(turns > 0, "the random line never changed turns");
    }

    /// Every placement that opens a conflict says so, and every settled
    /// conflict logs its winner, loser and the removed cells.
    #[test]
    fn conflicts_are_logged_from_start_to_outcome() {
        let mut seen = std::collections::HashMap::new();
        for seed in 1..=12u64 {
            let mut state = apply::new_game(2 + (seed % 3) as u8, "default", false, seed, "").unwrap();
            for step in 0..600usize {
                let game = apply::load_game(&state).unwrap();
                if game.state.is_empty() || game.prompt_stack.is_empty() {
                    break;
                }
                let actions = legal_actions(&game);
                let lbr = match state.pending.as_ref().map(|p| p.kind.as_str()) {
                    Some("treasure") => serde_json::json!({"type": "treasure", "keep": state.pending.as_ref().unwrap().keep_options[0]}),
                    Some("warOrder") => serde_json::json!({"type": "warOrder", "colour": state.war.as_ref().unwrap().conflicts[0].colour}),
                    Some("warSupport" | "revoltSupport") => serde_json::json!({"type": "support", "count": 0}),
                    Some("monument") => serde_json::json!({"type": "monument", "build": null}),
                    _ => convert::donor_action_to_lbr(&game, &actions[(step * 7 + seed as usize) % actions.len()]).unwrap(),
                };
                let seat = super::view::current_actor(&state);
                let next = apply::apply_actions(&state, seat, &[lbr]).unwrap();
                for row in &next.history[state.history.len()..] {
                    if matches!(row["a"].as_str(), Some("war" | "revolt")) {
                        let pos = row["p"].as_u64().unwrap() as usize;
                        let leader = state.leaders[pos].as_ref().expect("removed leader's old square");
                        assert_eq!(serde_json::json!(leader.s), row["l"]);
                        assert_eq!(serde_json::json!(leader.c), row["c"]);
                        assert!(next.leaders[pos].is_none());
                    }
                }
                state = next;
            }
            let mut open = 0i32;
            let mut last_was_outcome = false;
            for row in &state.history {
                if let Some(kind) = row["x"].as_str() {
                    assert!(matches!(row["a"].as_str(), Some("tile" | "leader")), "{row}");
                    *seen.entry(format!("start {kind}")).or_insert(0) += 1;
                    open += 1;
                }
                if row["a"] == "evict" {
                    assert!(!last_was_outcome, "a beaten leader is not an eviction: {row}");
                }
                last_was_outcome = matches!(row["a"].as_str(), Some("war" | "revolt"));
                if let Some(kind @ ("war" | "revolt")) = row["a"].as_str() {
                    assert!(open > 0, "outcome without a start: {row}");
                    assert_ne!(row["s"], row["l"], "{row}");
                    assert_eq!(row["n"].as_u64().unwrap() as usize, row["cells"].as_array().unwrap().len());
                    if kind == "revolt" {
                        assert_eq!(row["n"], 0, "a revolt removes no tiles: {row}");
                    }
                    *seen.entry(kind.to_string()).or_insert(0) += 1;
                }
                if matches!(row["a"].as_str(), Some("endTurn" | "pass")) || row["x"].is_null() && row["a"] == "tile" {
                    open = 0;
                }
            }
        }
        println!("{seen:?}");
        for key in ["start war", "start revolt", "war", "revolt"] {
            assert!(seen.get(key).copied().unwrap_or(0) > 0, "never saw {key}: {seen:?}");
        }
        // One placement can open several wars, but a revolt is always one.
        assert_eq!(seen["revolt"], seen["start revolt"], "{seen:?}");
        assert!(seen["war"] >= seen["start war"], "{seen:?}");
    }
}
