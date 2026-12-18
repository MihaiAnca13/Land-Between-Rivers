//! Applying LBR actions to the donor engine and recording the client history.

use serde_json::{json, Value};

use lbr::game::{Action, Error, Leader, Match, Player, Prompt, Stage, Tiles};
use lbr::puct::legal_actions;

use crate::convert::{to_donor_action_value, to_donor as view_to_donor};
use crate::view::{
    compute_standings, from_game, index_of, normal_actions_left, pos_of, project, redact_history,
    standings_from_game, Bag, Meta, ReplayStep, View, CELLS,
};

pub fn load_game(state: &View) -> Result<Match, String> {
    view_to_donor(
        state,
        state.seed.unwrap_or(0x5EED_1234_ABCD_9876),
    )
}

pub fn actor(game: &Match) -> i32 {
    if game.state.is_empty() || game.prompt_stack.is_empty() {
        return -1;
    }
    game.next_player()
        .index()
        .map(|index| index as i32)
        .unwrap_or(-1)
}

pub fn apply_actions(state: &View, seat: i32, actions: &[Value]) -> Result<View, String> {
    if actions.is_empty() {
        return Err("badAction".into());
    }
    let include_rng = state.rng.is_some();
    let mut game = load_game(state)?;
    let mut history = state.history.clone();
    let mut replay = state.replay.clone();
    let mut turn_number = state.turn_number;

    for action in actions {
        let turn_before = game.turn_player();
        let outcome = apply_one(&mut game, seat, action)?;
        history.extend(outcome.rows);
        replay.push(ReplayStep {
            seat,
            action: outcome.action,
        });
        if !game.state.is_empty() && game.turn_player() != turn_before {
            turn_number += 1;
        }
    }

    from_game(
        &game,
        Meta {
            map: &state.map,
            finish_round: state.finish_round,
            turn_number,
            history,
            display_names: state.display_names.clone(),
            last_action_id: state.last_action_id.clone(),
            replay,
            seed: state.seed,
            include_rng,
        },
    )
}

struct Outcome {
    rows: Vec<Value>,
    action: Value,
}

fn apply_one(game: &mut Match, seat: i32, action: &Value) -> Result<Outcome, String> {
    let kind = action.get("type").and_then(Value::as_str).unwrap_or("");
    if kind.is_empty() {
        return Err("badAction".into());
    }
    if game.state.is_empty() {
        return Err("gameOver".into());
    }

    let before = game.clone();
    let mut auto_war_order = false;
    if kind == "support" && game.next_state() == Stage::WarSelectLeader {
        if let Some(war) = &game.pending_wars {
            if let [conflict] = war.conflicts.as_slice() {
                if conflict.attacker.index().map(|index| index as i32) == Some(seat) {
                    let leader = conflict.conflict_leader;
                    game.try_step(Action::WarSelectLeader(leader))
                        .map_err(|error| error_text(error))?;
                    auto_war_order = true;
                }
            }
        }
    }
    if !auto_war_order && actor(game) != seat {
        return Err("notYourTurn".into());
    }

    let support_colour = if kind == "support" {
        match game.next_action() {
            Prompt::AddSupport(colour) => crate::view::tile_letter(colour).ok().map(str::to_string),
            _ => None,
        }
    } else {
        None
    };

    if kind == "endTurn" {
        if game.next_state() != Stage::Normal {
            return Err("badAction".into());
        }
        let passes = normal_actions_left(game).max(1);
        for _ in 0..passes {
            if game.state.is_empty() {
                break;
            }
            game.try_step(Action::Pass).map_err(|error| error_text(error))?;
        }
    } else if kind == "treasure" {
        apply_treasure(game, action)?;
    } else {
        let donor = to_donor_action(game, seat, action)?;
        game.try_step(donor).map_err(|error| error_text(error))?;
    }

    let mut rows = primary_row(seat, action, &before, game, support_colour.as_deref());
    let (conflicts, beaten) = support_colour
        .as_deref()
        .map(|colour| conflict_rows(&before, game, colour))
        .unwrap_or_default();
    if let Some(started) = conflict_started(&before, game) {
        if let Some(row) = rows.first_mut() {
            row["x"] = json!(started);
        }
    }
    rows.extend(conflicts);
    // The conflict row already says the loser's leader was removed; it was not
    // left without a temple.
    rows.extend(
        derived_rows(&before, game, seat, kind)
            .into_iter()
            .filter(|row| !(row["a"] == "evict" && beaten.iter().any(|&cell| row["p"] == cell))),
    );
    Ok(Outcome {
        rows,
        action: action.clone(),
    })
}

fn apply_treasure(game: &mut Match, action: &Value) -> Result<(), String> {
    let keep = action
        .get("keep")
        .and_then(Value::as_i64)
        .ok_or_else(|| "badTreasure".to_string())?;
    let keep = pos_of(keep.max(0) as usize)?;
    if game.next_state() != Stage::TakeTreasure {
        return Err("badTreasure".into());
    }
    let Prompt::TakeTreasure(available) = game.next_action() else {
        return Err("badTreasure".into());
    };
    if !available.contains(&keep) {
        return Err("badTreasure".into());
    }
    let max_distance = available
        .iter()
        .map(|pos| game.board.edge_distance(*pos))
        .max()
        .unwrap_or(0);
    if game.board.edge_distance(keep) != max_distance {
        return Err("badTreasure".into());
    }
    // The donor takes one treasure per decision. The LBR action keeps one and
    // takes the rest, so drive the donor through that chain here.
    while !game.state.is_empty() && game.next_state() == Stage::TakeTreasure {
        let Prompt::TakeTreasure(available) = game.next_action() else {
            break;
        };
        if available.len() <= 1 {
            break;
        }
        let take = available
            .iter()
            .filter(|pos| **pos != keep)
            .min_by_key(|pos| game.board.edge_distance(**pos))
            .copied();
        let Some(take) = take else {
            break;
        };
        game.try_step(Action::TakeTreasure(take))
            .map_err(|error| error_text(error))?;
    }
    Ok(())
}

fn primary_row(
    seat: i32,
    action: &Value,
    before: &Match,
    after: &Match,
    support_colour: Option<&str>,
) -> Vec<Value> {
    let kind = action.get("type").and_then(Value::as_str).unwrap_or("");
    let pos = action.get("pos").and_then(Value::as_i64).unwrap_or(-1);
    let colour = action.get("colour").and_then(Value::as_str).unwrap_or("");
    match kind {
        "placeTile" => vec![json!({"s": seat, "a": "tile", "c": colour, "p": pos})],
        "placeLeader" => vec![json!({"s": seat, "a": "leader", "c": colour, "p": pos})],
        "withdrawLeader" => vec![json!({"s": seat, "a": "withdraw", "c": colour})],
        "catastrophe" => vec![json!({"s": seat, "a": "cat", "p": pos})],
        "swap" => {
            let tiles = action.get("tiles").cloned().unwrap_or_else(|| json!({}));
            let total: i64 = ["R", "B", "G", "K"]
                .iter()
                .map(|colour| action["tiles"].get(colour).and_then(Value::as_i64).unwrap_or(0))
                .sum();
            let drawn = bag_delta(before, after);
            vec![json!({"s": seat, "a": "swap", "t": tiles, "n": total, "d": drawn})]
        }
        "pass" => vec![json!({"s": seat, "a": "pass"})],
        "endTurn" => vec![json!({"s": seat, "a": "endTurn"})],
        "treasure" => {
            let keep = action.get("keep").and_then(Value::as_i64).unwrap_or(-1);
            let taken = before
                .next_player()
                .index()
                .map(|index| {
                    after.players.0[index]
                        .score_treasure
                        .saturating_sub(before.players.0[index].score_treasure)
                })
                .unwrap_or(0);
            let cells: Vec<usize> = (0..CELLS)
                .filter(|&index| {
                    pos_of(index).is_ok_and(|pos| {
                        before.board.get_treasure(pos) && !after.board.get_treasure(pos)
                    })
                })
                .collect();
            vec![json!({"s": seat, "a": "treasure", "keep": keep, "n": taken, "cells": cells})]
        }
        "warOrder" => vec![json!({
            "s": seat,
            "a": "warOrder",
            "c": action.get("colour").and_then(Value::as_str).unwrap_or("")
        })],
        "support" => vec![json!({
            "s": seat,
            "a": "support",
            "n": action.get("count").and_then(Value::as_i64).unwrap_or(0),
            "c": support_colour.unwrap_or("R")
        })],
        "monument" => {
            let build = action.get("build");
            if build.map(Value::is_null).unwrap_or(true) {
                vec![json!({"s": seat, "a": "declineMonument"})]
            } else {
                vec![json!({
                    "s": seat,
                    "a": "monument",
                    "p": build.and_then(|build| build.get("at")).and_then(Value::as_i64).unwrap_or(-1),
                    "t": build.and_then(|build| build.get("type")).and_then(Value::as_str).unwrap_or("")
                })]
            }
        }
        _ => vec![json!({"s": seat, "a": kind})],
    }
}

/// "war" or "revolt" when this action opened a conflict, so the placement's
/// log row can say what it started.
fn conflict_started(before: &Match, after: &Match) -> Option<&'static str> {
    if before.pending_wars.is_none() && after.pending_wars.is_some() {
        Some("war")
    } else if before.pending_revolt.is_none() && after.pending_revolt.is_some() {
        Some("revolt")
    } else {
        None
    }
}

/// The outcome of the conflict this support action (in `support` tiles)
/// settled: winner, loser and the cells whose tiles the loser lost besides the
/// leader. Also returns the cells the beaten leaders stood on.
fn conflict_rows(before: &Match, after: &Match, support: &str) -> (Vec<Value>, Vec<usize>) {
    let pending = |game: &Match| -> Vec<lbr::game::Conflict> {
        let wars = game.pending_wars.iter().flat_map(|war| war.conflicts.iter().copied());
        game.pending_revolt.into_iter().chain(wars).collect()
    };
    let still_pending = pending(after);
    let mut rows = Vec::new();
    let mut beaten = Vec::new();
    for conflict in pending(before) {
        let leader = conflict.conflict_leader;
        let Ok(colour) = crate::view::leader_letter(leader) else {
            continue;
        };
        // Revolts are always fought with temples.
        if (if conflict.is_internal { "R" } else { colour }) != support
            || still_pending
                .iter()
                .any(|c| c.is_internal == conflict.is_internal && c.conflict_leader == leader)
        {
            continue;
        }
        let stands = |pos| after.board.get_leader(pos) == leader;
        let (winner, loser, loser_pos) = match (stands(conflict.attacker_pos), stands(conflict.defender_pos)) {
            (true, false) => (conflict.attacker, conflict.defender, conflict.defender_pos),
            (false, true) => (conflict.defender, conflict.attacker, conflict.attacker_pos),
            _ => continue,
        };
        beaten.push(index_of(loser_pos));
        let seat = |player: Player| player.index().map(|index| index as i32).unwrap_or(-1);
        let cells: Vec<usize> = (0..CELLS)
            .filter(|&index| {
                pos_of(index).is_ok_and(|pos| {
                    let tile = before.board.get_tile_type(pos);
                    crate::view::tile_letter(tile).ok() == Some(colour)
                        && after.board.get_tile_type(pos) == lbr::game::TileKind::Empty
                })
            })
            .collect();
        rows.push(json!({
            "s": seat(winner),
            "a": if conflict.is_internal { "revolt" } else { "war" },
            "c": colour,
            "l": seat(loser),
            "p": index_of(loser_pos),
            "n": cells.len(),
            "cells": cells,
        }));
    }
    (rows, beaten)
}

fn derived_rows(before: &Match, after: &Match, seat: i32, kind: &str) -> Vec<Value> {
    let mut rows = evictions(before, after, seat, kind);
    let turn_changed = !after.state.is_empty() && after.turn_player() != before.turn_player();
    let finished = after.state.is_empty() && !before.state.is_empty();
    if turn_changed || finished {
        let (draws, short) = refresh_draws(before, after);
        rows.push(json!({"s": -1, "a": "refresh", "d": draws, "short": short}));
    }
    if finished {
        rows.push(json!({"s": -1, "a": "over", "r": finish_reason(after)}));
    }
    rows
}

fn finish_reason(game: &Match) -> &'static str {
    if game.bag.sum() == 0 {
        "bag"
    } else if game.board.treasures.count_ones() <= 2 {
        "treasures"
    } else {
        "bag"
    }
}

fn bag_delta(before: &Match, after: &Match) -> Bag {
    Bag {
        r: (before.bag.red as i32 - after.bag.red as i32).max(0),
        b: (before.bag.blue as i32 - after.bag.blue as i32).max(0),
        g: (before.bag.green as i32 - after.bag.green as i32).max(0),
        k: (before.bag.black as i32 - after.bag.black as i32).max(0),
    }
}

fn hand(game: &Match, seat: usize) -> Bag {
    let player = &game.players.0[seat];
    Bag {
        r: player.hand_red as i32,
        b: player.hand_blue as i32,
        g: player.hand_green as i32,
        k: player.hand_black as i32,
    }
}

fn refresh_draws(before: &Match, after: &Match) -> (Vec<Bag>, bool) {
    let total = bag_delta(before, after);
    let mut draws = Vec::new();
    let mut assigned = Bag::default();
    for seat in 0..after.num_players as usize {
        let before_hand = hand(before, seat);
        let after_hand = hand(after, seat);
        let draw = Bag {
            r: (after_hand.r - before_hand.r).max(0),
            b: (after_hand.b - before_hand.b).max(0),
            g: (after_hand.g - before_hand.g).max(0),
            k: (after_hand.k - before_hand.k).max(0),
        };
        assigned.r += draw.r;
        assigned.b += draw.b;
        assigned.g += draw.g;
        assigned.k += draw.k;
        draws.push(draw);
    }
    // Same-colour spend-and-draw hides part of the hand increase in the net
    // diff. Attribute the bag's remaining delta to the player who acted.
    let active = before
        .turn_player()
        .index()
        .unwrap_or(0)
        .min(draws.len().saturating_sub(1));
    if let Some(draw) = draws.get_mut(active) {
        draw.r += (total.r - assigned.r).max(0);
        draw.b += (total.b - assigned.b).max(0);
        draw.g += (total.g - assigned.g).max(0);
        draw.k += (total.k - assigned.k).max(0);
    }
    let short = after.bag.sum() == 0 && !after.finish_round;
    (draws, short)
}

fn evictions(before: &Match, after: &Match, seat: i32, kind: &str) -> Vec<Value> {
    let before_leaders = leader_map(before);
    let after_leaders = leader_map(after);
    let mut rows = Vec::new();
    for index in 0..CELLS {
        let Some((owner, colour)) = before_leaders[index].clone() else {
            continue;
        };
        if after_leaders[index].is_some() {
            continue;
        }
        if kind == "withdrawLeader" || (kind == "placeLeader" && owner == seat) {
            continue;
        }
        // A leader that merely moved to another cell is not an eviction.
        if after_leaders
            .iter()
            .any(|entry| *entry == Some((owner, colour.clone())))
        {
            continue;
        }
        rows.push(json!({
            "s": seat,
            "a": "evict",
            "p": index as i32,
            "o": owner,
            "c": colour,
        }));
    }
    rows
}

fn leader_map(game: &Match) -> Vec<Option<(i32, String)>> {
    (0..CELLS)
        .map(|index| {
            let pos = pos_of(index).ok()?;
            let leader = game.board.get_leader(pos);
            if leader == Leader::None {
                return None;
            }
            let owner = game.board.get_player(pos).index()? as i32;
            let colour = crate::view::leader_letter(leader).ok()?.to_string();
            Some((owner, colour))
        })
        .collect()
}

fn to_donor_action(game: &Match, _seat: i32, action: &Value) -> Result<Action, String> {
    to_donor_action_value(game, action)
}

pub fn error_text(error: Error) -> String {
    match error {
        Error::NoExternalConflict
        | Error::NotInConflict
        | Error::LeaderNotInConflict
        | Error::LeadersDisconnected
        | Error::InvalidAction(..) => "badAction",
        Error::NotEnoughTiles => "notEnoughTiles",
        Error::NoCatastrophes => "noCatastrophes",
        Error::CannotPlaceOverLeader => "occupied",
        Error::CannotPlaceTileOverTile => "occupied",
        Error::MustPlaceBlueOnRiver => "blueOnLand",
        Error::CannotPlaceNonBlueOnRiver => "landOnRiver",
        Error::CannotJoinThreeKingdoms => "threeKingdoms",
        Error::CannotPlaceLeaderNotAdjacentToTemple => "notAdjacentTemple",
        Error::CannotPlaceLeaderOnRiver => "river",
        Error::CannotPlaceLeaderOnCatastrophe
        | Error::CannotPlaceTileOnCatastrophe
        | Error::CannotPlaceCatastropheOnCatastrophe => "catastrophe",
        Error::CannotPlaceLeaderJoiningTwoKingdoms => "joinTwoKingdoms",
        Error::CannotMoveOtherLeader => "notYourTurn",
        Error::AlreadySentSupport => "badSupport",
        Error::NoTreasure | Error::MustTakeBorderTreasureFirst => "badTreasure",
        Error::GameOver => "gameOver",
        Error::CannotPlaceOverTreasure => "treasure",
        Error::MonumentNot2x2 => "badMonument",
        Error::CannotPlaceCatastropheOnMonument
        | Error::CannotPlaceLeaderOnMonument
        | Error::CannotPlaceTileOnMonument => "monument",
        Error::CannotWithdrawLeader => "noLeader",
        Error::OutOfBounds => "badCell",
        Error::CannotSplitAndRejoin => "splitRejoin",
    }
    .to_string()
}

pub fn legal_cells(state: &View, seat: i32, mode: &str, colour: &str) -> Result<Vec<i32>, String> {
    let game = load_game(state)?;
    if actor(&game) != seat {
        return Ok(Vec::new());
    }
    let mut cells = Vec::new();
    for action in legal_actions(&game) {
        let pos = match &action {
            Action::PlaceTile { pos, tile_type } => {
                if mode == "tile" && crate::view::tile_letter(*tile_type).ok() == Some(colour) {
                    Some(*pos)
                } else {
                    None
                }
            }
            Action::PlaceLeader { pos, leader } => {
                if mode == "leader" && crate::view::leader_letter(*leader).ok() == Some(colour) {
                    Some(*pos)
                } else {
                    None
                }
            }
            Action::PlaceCatastrophe(pos) if mode == "catastrophe" => Some(*pos),
            _ => None,
        };
        if let Some(pos) = pos {
            cells.push(index_of(pos) as i32);
        }
    }
    cells.sort_unstable();
    cells.dedup();
    Ok(cells)
}

pub fn check(state: &View, seat: i32, kind: &str, colour: &str, pos: i32) -> Result<Option<String>, String> {
    let game = load_game(state)?;
    if game.state.is_empty() {
        return Ok(Some("gameOver".into()));
    }
    if actor(&game) != seat {
        return Ok(Some("notYourTurn".into()));
    }
    let pos = pos_of(pos.max(0) as usize)?;
    let action = match kind {
        "tile" => Action::PlaceTile {
            pos,
            tile_type: crate::view::colour_tile(colour)?,
        },
        "leader" => Action::PlaceLeader {
            pos,
            leader: crate::view::colour_leader(colour)?,
        },
        "catastrophe" => Action::PlaceCatastrophe(pos),
        _ => return Ok(Some("badAction".into())),
    };
    let mut probe = game;
    match probe.try_step(action) {
        Ok(_) => Ok(None),
        Err(error) => Ok(Some(error_text(error))),
    }
}

pub fn finish(state: &View, reason: &str) -> Result<View, String> {
    let include_rng = state.rng.is_some();
    let mut game = load_game(state)?;
    game.state.clear();
    game.prompt_stack.clear();
    game.pending_revolt = None;
    game.pending_wars = None;
    let mut history = state.history.clone();
    history.push(json!({"s": -1, "a": "over", "r": reason}));
    let mut view = from_game(
        &game,
        Meta {
            map: &state.map,
            finish_round: state.finish_round,
            turn_number: state.turn_number,
            history,
            display_names: state.display_names.clone(),
            last_action_id: state.last_action_id.clone(),
            replay: state.replay.clone(),
            seed: state.seed,
            include_rng,
        },
    )?;
    view.game_over = true;
    view.standings = Some(standings_from_game(&game));
    Ok(view)
}

pub fn standings(state: &View) -> Result<crate::view::Standings, String> {
    Ok(compute_standings(state))
}

pub fn replay_positions(
    state: &View,
    pov: i32,
    visible: &[i32],
    reveal_scores: bool,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    let seed = state.seed.ok_or_else(|| "notReplayable".to_string())?;
    let first = state
        .history
        .first()
        .ok_or_else(|| "notReplayable".to_string())?;
    let hands: Vec<Bag> = first
        .get("h")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .ok_or_else(|| "notReplayable".to_string())?;
    let mut game = initial_game(
        state.num_seats,
        &state.map,
        state.finish_round,
        seed,
        &hands,
    )?;
    let mut snapshots = Vec::new();
    snapshots.push(snapshot(&game, state));

    let mut steps = state.replay.iter();
    for entry in state.history.iter().skip(1) {
        if is_decision(entry) {
            if let Some(step) = steps.next() {
                if let Ok(outcome) = apply_one(&mut game, step.seat, &step.action) {
                    let _ = outcome;
                }
            }
        }
        if entry.get("a").and_then(Value::as_str) == Some("over") {
            game.state.clear();
            game.prompt_stack.clear();
            game.pending_revolt = None;
            game.pending_wars = None;
        }
        snapshots.push(snapshot(&game, state));
    }
    // If the action log has steps without a history row, keep the final
    // position available but do not emit an extra replay frame.
    let mut history = state.history.clone();
    redact_history(&mut history);
    let positions = snapshots
        .into_iter()
        .map(|view| {
            serde_json::to_value(project(&view, pov, visible, reveal_scores))
                .unwrap_or(Value::Null)
        })
        .collect();
    Ok((positions, history))
}

fn snapshot(game: &Match, state: &View) -> View {
    let mut view = from_game(
        game,
        Meta {
            map: &state.map,
            finish_round: state.finish_round,
            turn_number: state.turn_number,
            history: state.history.clone(),
            display_names: state.display_names.clone(),
            last_action_id: None,
            replay: Vec::new(),
            seed: state.seed,
            include_rng: false,
        },
    )
    .unwrap_or_else(|_| state.clone());
    view.game_over = game.state.is_empty();
    if view.game_over {
        view.standings = Some(standings_from_game(game));
    }
    view
}

fn is_decision(entry: &Value) -> bool {
    matches!(
        entry.get("a").and_then(Value::as_str),
        Some(
            "tile"
                | "leader"
                | "withdraw"
                | "cat"
                | "swap"
                | "treasure"
                | "declineMonument"
                | "monument"
                | "warOrder"
                | "support"
                | "pass"
                | "endTurn"
        )
    )
}

pub fn new_game(
    num_seats: u8,
    map: &str,
    finish_round: bool,
    seed: u64,
    hands_json: &str,
) -> Result<View, String> {
    let hands: Vec<Bag> = if hands_json.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(hands_json).map_err(|error| error.to_string())?
    };
    let game = initial_game(num_seats, map, finish_round, seed, &hands)?;
    let map_name = lbr::maps::builtin_map(map)
        .map(|spec| spec.name)
        .unwrap_or_else(|| lbr::maps::MapSpec::default_map().name);
    let hands = (0..num_seats as usize)
        .map(|seat| Bag {
            r: game.players.0[seat].hand_red as i32,
            b: game.players.0[seat].hand_blue as i32,
            g: game.players.0[seat].hand_green as i32,
            k: game.players.0[seat].hand_black as i32,
        })
        .collect::<Vec<_>>();
    let history = vec![json!({
        "s": -1,
        "a": "start",
        "n": num_seats,
        "h": hands,
        "t": 0,
    })];
    from_game(
        &game,
        Meta {
            map: &map_name,
            finish_round,
            turn_number: 1,
            history,
            display_names: None,
            last_action_id: None,
            replay: Vec::new(),
            seed: Some(seed),
            include_rng: true,
        },
    )
}

fn initial_game(
    num_seats: u8,
    map: &str,
    finish_round: bool,
    seed: u64,
    hands: &[Bag],
) -> Result<Match, String> {
    if !(2..=4).contains(&num_seats) {
        return Err("numSeats must be 2..4".to_string());
    }
    let spec = lbr::maps::builtin_map(map).unwrap_or_else(lbr::maps::MapSpec::default_map);
    let mut game = spec.start_game_start(num_seats, seed, Player::Player1);
    game.finish_round = finish_round;
    if hands.is_empty() {
        return Ok(game);
    }
    game.bag = Tiles {
        red: 57u8.saturating_sub(game.board.temple_count()),
        black: 30,
        green: 30,
        blue: 36,
    };
    for (seat, hand) in hands.iter().take(num_seats as usize).enumerate() {
        let player = &mut game.players.0[seat];
        player.hand_red = hand.r.clamp(0, 255) as u8;
        player.hand_blue = hand.b.clamp(0, 255) as u8;
        player.hand_green = hand.g.clamp(0, 255) as u8;
        player.hand_black = hand.k.clamp(0, 255) as u8;
        game.bag.red = game.bag.red.saturating_sub(player.hand_red);
        game.bag.blue = game.bag.blue.saturating_sub(player.hand_blue);
        game.bag.green = game.bag.green.saturating_sub(player.hand_green);
        game.bag.black = game.bag.black.saturating_sub(player.hand_black);
    }
    Ok(game)
}

pub fn project_json(
    state_json: &str,
    pov: i32,
    visible_seats_json: &str,
    reveal_scores: bool,
) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return json!({"error": format!("bad state: {error}")}).to_string(),
    };
    let visible: Vec<i32> = serde_json::from_str(visible_seats_json).unwrap_or_default();
    serde_json::to_string(&project(&state, pov, &visible, reveal_scores))
        .unwrap_or_else(|error| json!({"error": error.to_string()}).to_string())
}

pub fn replay_json(
    state_json: &str,
    pov: i32,
    visible_seats_json: &str,
    reveal_scores: bool,
) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return json!({"error": format!("bad state: {error}")}).to_string(),
    };
    let visible: Vec<i32> = serde_json::from_str(visible_seats_json).unwrap_or_default();
    match replay_positions(&state, pov, &visible, reveal_scores) {
        Ok((positions, history)) => json!({"history": history, "positions": positions}).to_string(),
        Err(error) => json!({"error": error}).to_string(),
    }
}

pub fn apply_actions_json(state_json: &str, seat: i32, actions_json: &str) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return json!({"error": format!("bad state: {error}")}).to_string(),
    };
    let actions: Vec<Value> = match serde_json::from_str(actions_json) {
        Ok(actions) => actions,
        Err(error) => return json!({"error": format!("bad actions: {error}")}).to_string(),
    };
    match apply_actions(&state, seat, &actions) {
        Ok(view) => json!({"state": view}).to_string(),
        Err(error) => json!({"error": error}).to_string(),
    }
}

pub fn new_game_json(
    num_seats: u8,
    map: &str,
    finish_round: bool,
    seed: u64,
    hands_json: &str,
) -> String {
    match new_game(num_seats, map, finish_round, seed, hands_json) {
        Ok(view) => serde_json::to_string(&view)
            .unwrap_or_else(|error| json!({"error": error.to_string()}).to_string()),
        Err(error) => json!({"error": error}).to_string(),
    }
}

pub fn finish_json(state_json: &str, reason: &str) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return json!({"error": format!("bad state: {error}")}).to_string(),
    };
    match finish(&state, reason) {
        Ok(view) => serde_json::to_string(&view)
            .unwrap_or_else(|error| json!({"error": error.to_string()}).to_string()),
        Err(error) => json!({"error": error}).to_string(),
    }
}

pub fn standings_json(state_json: &str) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return json!({"error": format!("bad state: {error}")}).to_string(),
    };
    match standings(&state) {
        Ok(value) => serde_json::to_string(&value)
            .unwrap_or_else(|error| json!({"error": error.to_string()}).to_string()),
        Err(error) => json!({"error": error}).to_string(),
    }
}

pub fn legal_cells_json(state_json: &str, seat: i32, mode: &str, colour: &str) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return json!({"error": format!("bad state: {error}")}).to_string(),
    };
    match legal_cells(&state, seat, mode, colour) {
        Ok(cells) => serde_json::to_string(&cells).unwrap_or_else(|_| "[]".to_string()),
        Err(error) => json!({"error": error}).to_string(),
    }
}

pub fn check_json(state_json: &str, seat: i32, kind: &str, colour: &str, pos: i32) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return format!("bad state: {error}"),
    };
    match check(&state, seat, kind, colour, pos) {
        Ok(Some(error)) => error,
        Ok(None) => String::new(),
        Err(error) => error,
    }
}

pub fn conflict_standing_json(state_json: &str, pending_json: &str) -> String {
    let state: View = match serde_json::from_str(state_json) {
        Ok(state) => state,
        Err(error) => return json!({"error": format!("bad state: {error}")}).to_string(),
    };
    let pending: crate::view::PendingView = match serde_json::from_str(pending_json) {
        Ok(pending) => pending,
        Err(error) => return json!({"error": format!("bad pending: {error}")}).to_string(),
    };
    match crate::view::conflict_standing(&state, &pending) {
        Some(value) => value.to_string(),
        None => "null".to_string(),
    }
}
