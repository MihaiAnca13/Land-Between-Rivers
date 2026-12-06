//! LBR web bindings.
//!
//! The game rules and every transition live in the donor engine (`TnEGame`).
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
        assert_eq!(donor.play_action_stack, rebuilt.play_action_stack);
        assert_eq!(donor.state, rebuilt.state);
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
    use tne::puct::legal_actions;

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
}
