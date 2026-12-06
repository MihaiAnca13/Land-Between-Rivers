//! Browser binding used by the LBR Vue client.

use wasm_bindgen::prelude::*;

use crate::apply;

#[wasm_bindgen(js_name = rulesVersion)]
pub fn rules_version() -> u32 {
    crate::RULES_VERSION
}

#[wasm_bindgen(js_name = newGame)]
pub fn new_game(
    num_seats: u8,
    map: &str,
    finish_round: bool,
    seed: f64,
    hands_json: &str,
) -> String {
    // The browser never receives the private donor engine. It does receive the
    // RNG state for the synthetic test/opening states built in the page.
    apply::new_game_json(num_seats, map, finish_round, seed as u64, hands_json)
}

#[wasm_bindgen(js_name = applyActions)]
pub fn apply_actions(state_json: &str, seat: i32, actions_json: &str) -> String {
    apply::apply_actions_json(state_json, seat, actions_json)
}

#[wasm_bindgen(js_name = project)]
pub fn project(
    state_json: &str,
    pov: i32,
    visible_seats_json: &str,
    reveal_scores: bool,
) -> String {
    apply::project_json(state_json, pov, visible_seats_json, reveal_scores)
}

#[wasm_bindgen(js_name = replay)]
pub fn replay(state_json: &str, pov: i32, visible_seats_json: &str, reveal_scores: bool) -> String {
    apply::replay_json(state_json, pov, visible_seats_json, reveal_scores)
}

#[wasm_bindgen(js_name = legalCells)]
pub fn legal_cells(state_json: &str, seat: i32, mode: &str, colour: &str) -> String {
    apply::legal_cells_json(state_json, seat, mode, colour)
}

#[wasm_bindgen(js_name = check)]
pub fn check(state_json: &str, seat: i32, kind: &str, colour: &str, pos: i32) -> String {
    apply::check_json(state_json, seat, kind, colour, pos)
}

#[wasm_bindgen(js_name = conflictStanding)]
pub fn conflict_standing(state_json: &str, pending_json: &str) -> String {
    apply::conflict_standing_json(state_json, pending_json)
}

#[wasm_bindgen(js_name = standings)]
pub fn standings(state_json: &str) -> String {
    apply::standings_json(state_json)
}

#[wasm_bindgen(js_name = finish)]
pub fn finish(state_json: &str, reason: &str) -> String {
    apply::finish_json(state_json, reason)
}

#[wasm_bindgen(js_name = currentActor)]
pub fn current_actor(state_json: &str) -> i32 {
    crate::current_actor_json(state_json)
}
