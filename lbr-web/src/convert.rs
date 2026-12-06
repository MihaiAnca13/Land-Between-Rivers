//! LBR JSON view <-> donor position conversion.
//!
//! The donor engine owns every rule. This module only translates between the
//! browser/server JSON shape and `TnEGame`, and rebuilds the donor's pending
//! action stack for the current decision.

use serde_json::Value;

use tne::game::{
    Bitboard, Board, Conflict, ExternalConflict, GameState, Leader, Monument, MonumentType,
    MoveHistory, Player, PlayerAction, PlayerState, Players, Rng, TileType, Tiles, TnEGame, W,
};
use tne::maps::builtin_map;

use crate::view::{
    board_adjacent_temples, colour_leader, colour_tile, conflict_view, count_in_kingdom, index_of,
    pos_of, player_of, View, CELLS,
};

fn monument_of(code: &str) -> Result<MonumentType, String> {
    crate::view::monument_type(code)
}

pub fn to_donor(state: &View, seed: u64) -> Result<TnEGame, String> {
    if !(2..=4).contains(&state.num_seats) {
        return Err(format!("numSeats {} is not 2..4", state.num_seats));
    }
    let board = build_board(state)?;
    let players = build_players(state)?;
    let active = player_of(state.active_seat as i32)?;
    let start_player = state
        .start_player
        .map(|seat| player_of(seat as i32))
        .transpose()?
        .unwrap_or(Player::Player1);
    let external_conflict = state
        .war
        .as_ref()
        .map(|war| {
            Ok::<_, String>(ExternalConflict {
                conflicts: war
                    .conflicts
                    .iter()
                    .map(|conflict| build_conflict(&board, conflict, false))
                    .collect::<Result<Vec<_>, _>>()?,
                unification_tile_pos: pos_of(war.at.max(0) as usize)?,
                unification_tile_type: colour_tile(&war.placed_colour)?,
            })
        })
        .transpose()?;
    let internal_conflict = state
        .revolt
        .as_ref()
        .map(|revolt| build_conflict(&board, revolt, true))
        .transpose()?;
    let mut game = TnEGame {
        board,
        players,
        move_history: MoveHistory::new(),
        bag: Tiles {
            red: state.bag.r.clamp(0, 255) as u8,
            blue: state.bag.b.clamp(0, 255) as u8,
            green: state.bag.g.clamp(0, 255) as u8,
            black: state.bag.k.clamp(0, 255) as u8,
        },
        available_monuments: state
            .available_monuments
            .iter()
            .map(|code| monument_of(code))
            .collect::<Result<Vec<_>, _>>()?,
        monuments: state
            .monuments
            .iter()
            .map(|monument| {
                Ok(Monument {
                    monument_type: monument_of(&monument.t)?,
                    pos_top_left: pos_of(monument.at.max(0) as usize)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
        state: vec![GameState::Normal],
        play_action_stack: Vec::new(),
        player_turn: active,
        last_player: Player::None,
        last_player_normal_action: Player::None,
        last_action_player: Player::None,
        num_players: state.num_seats,
        start_player,
        rng: Rng(state.rng.unwrap_or(seed)),
        finish_round: state.finish_round,
        internal_conflict,
        external_conflict,
    };

    if state.game_over {
        game.state.clear();
        game.play_action_stack.clear();
        return Ok(game);
    }

    let normal_left = 2u32.saturating_sub(state.actions_used as u32).min(2);
    for _ in 0..normal_left {
        game.play_action_stack
            .push((active, PlayerAction::Normal));
    }

    match &state.pending {
        None => {
            if normal_left == 0 {
                // A save should not have an empty turn stack, but keep the
                // donor usable rather than panicking in `next()`.
                game.play_action_stack
                    .push((active, PlayerAction::Normal));
            }
        }
        Some(pending) => match pending.kind.as_str() {
            "treasure" => {
                let player = player_of(pending.seat)?;
                let keep_positions = pending
                    .keep_options
                    .iter()
                    .map(|pos| pos_of(*pos as usize))
                    .collect::<Result<Vec<_>, _>>()?;
                // The view only carries the legal *keep* choices. The donor's
                // TakeTreasure action needs every treasure in the trader's
                // kingdom, so rebuild that list from the board.
                let available = game
                    .players
                    .get(player)
                    .get_leader(Leader::Green)
                    .map(|pos| {
                        game.board
                            .find_kingdom(pos, &mut Bitboard::new())
                            .treasures()
                            .to_vec()
                    })
                    .filter(|treasures| treasures.len() > 1)
                    .unwrap_or(keep_positions);
                game.play_action_stack
                    .push((player, PlayerAction::TakeTreasure(available)));
                game.state = vec![GameState::Normal, GameState::TakeTreasure];
            }
            "monument" => {
                let offer = pending
                    .offers
                    .first()
                    .ok_or("monument decision has no offers")?;
                let types = offer
                    .types
                    .iter()
                    .map(|code| monument_of(code))
                    .collect::<Result<Vec<_>, _>>()?;
                game.play_action_stack.push((
                    player_of(pending.seat)?,
                    PlayerAction::BuildMonument(pos_of(offer.at.max(0) as usize)?, types),
                ));
                game.state = vec![GameState::Normal, GameState::BuildMonument];
            }
            "warOrder" => {
                let war = state.war.as_ref().ok_or("warOrder without a war")?;
                let mut flags = PlayerAction::SelectLeader {
                    red: false,
                    blue: false,
                    green: false,
                    black: false,
                };
                if let PlayerAction::SelectLeader {
                    red,
                    blue,
                    green,
                    black,
                } = &mut flags
                {
                    for conflict in &war.conflicts {
                        match conflict.colour.as_str() {
                            "R" => *red = true,
                            "B" => *blue = true,
                            "G" => *green = true,
                            "K" => *black = true,
                            other => return Err(format!("unknown conflict colour {other}")),
                        }
                    }
                }
                game.play_action_stack
                    .push((player_of(pending.seat)?, flags));
                game.state = vec![GameState::WarSelectLeader];
            }
            "warSupport" => {
                let colour = colour_tile(
                    pending
                        .colour
                        .as_deref()
                        .ok_or("warSupport without a colour")?,
                )?;
                game.play_action_stack.push((
                    player_of(pending.seat)?,
                    PlayerAction::AddSupport(colour),
                ));
                game.state = vec![GameState::AddSupport];
            }
            "revoltSupport" => {
                game.play_action_stack.push((
                    player_of(pending.seat)?,
                    PlayerAction::AddSupport(TileType::Red),
                ));
                game.state = vec![GameState::AddSupport];
            }
            other => return Err(format!("unsupported pending kind {other}")),
        },
    }

    Ok(game)
}

fn build_board(state: &View) -> Result<Board, String> {
    let spec = builtin_map(&state.map)
        .ok_or_else(|| format!("unknown LBR map '{}'", state.map))?;
    let mut board = Board::from_layout(spec.river, Bitboard::new(), spec.width, spec.height);

    for index in 0..CELLS {
        let pos = pos_of(index)?;
        if state.treasures.get(index).copied().unwrap_or(false) {
            board.set_treasure(pos, true);
        }
        match state.tiles.get(index).copied().unwrap_or(0) {
            0 => {}
            1 => board.set_tile_type(pos, TileType::Red),
            2 => board.set_tile_type(pos, TileType::Blue),
            3 => board.set_tile_type(pos, TileType::Green),
            4 => board.set_tile_type(pos, TileType::Black),
            5 => {}
            other => return Err(format!("bad tile code {other} at {index}")),
        }
        if let Some(leader) = state.leaders.get(index).and_then(|leader| leader.as_ref()) {
            board.set_leader(pos, colour_leader(&leader.c)?);
            board.set_player(pos, player_of(leader.s)?);
        }
        if state.catastrophes.get(index).copied().unwrap_or(false) {
            board.set_catastrophe(pos, true);
        }
    }

    for monument in &state.monuments {
        let top_left = monument.at.max(0) as usize;
        for cell in [top_left, top_left + 1, top_left + W, top_left + W + 1] {
            board.set_monument(pos_of(cell)?, true);
        }
    }

    board.unification_tile = if state.unification >= 0 {
        Some(pos_of(state.unification as usize)?)
    } else {
        None
    };
    Ok(board)
}

fn build_players(state: &View) -> Result<Players, String> {
    let mut players = [PlayerState::new(); 4];
    for (seat, record) in state.players.iter().enumerate().take(state.num_seats as usize) {
        let mut player = PlayerState::new();
        player.hand_red = record.hand.r.clamp(0, 255) as u8;
        player.hand_blue = record.hand.b.clamp(0, 255) as u8;
        player.hand_green = record.hand.g.clamp(0, 255) as u8;
        player.hand_black = record.hand.k.clamp(0, 255) as u8;
        player.score_red = record.score.r.clamp(0, 255) as u8;
        player.score_blue = record.score.b.clamp(0, 255) as u8;
        player.score_green = record.score.g.clamp(0, 255) as u8;
        player.score_black = record.score.k.clamp(0, 255) as u8;
        player.score_treasure = record.treasures.clamp(0, 255) as u8;
        player.num_catastrophes = record.catastrophes.clamp(0, 255) as u8;
        player.placed_red_leader = record.leaders.r.map(|pos| pos_of(pos as usize)).transpose()?;
        player.placed_blue_leader = record.leaders.b.map(|pos| pos_of(pos as usize)).transpose()?;
        player.placed_green_leader = record.leaders.g.map(|pos| pos_of(pos as usize)).transpose()?;
        player.placed_black_leader = record.leaders.k.map(|pos| pos_of(pos as usize)).transpose()?;
        players[seat] = player;
    }
    Ok(Players(players))
}

fn build_conflict(
    board: &Board,
    conflict: &crate::view::ConflictView,
    internal: bool,
) -> Result<Conflict, String> {
    let colour = colour_tile(&conflict.colour)?;
    let attacker_pos = pos_of(conflict.attacker_pos.max(0) as usize)?;
    let defender_pos = pos_of(conflict.defender_pos.max(0) as usize)?;
    let (attacker_base, defender_base) = if internal {
        (
            board_adjacent_temples(board, attacker_pos),
            board_adjacent_temples(board, defender_pos),
        )
    } else {
        (
            count_in_kingdom(board, attacker_pos, colour, board.unification_tile),
            count_in_kingdom(board, defender_pos, colour, board.unification_tile),
        )
    };
    Ok(Conflict {
        is_internal: internal,
        conflict_leader: colour_leader(&conflict.colour)?,
        attacker: player_of(conflict.attacker)?,
        attacker_pos,
        attacker_support: conflict.attacker_support.clamp(0, 255) as u8,
        attacker_sent_support: conflict.attacker_sent,
        attacker_base_strength: attacker_base,
        defender: player_of(conflict.defender)?,
        defender_pos,
        defender_support: conflict.defender_support.clamp(0, 255) as u8,
        defender_sent_support: conflict.defender_sent,
        defender_base_strength: defender_base,
    })
}

/// Convert a donor conflict into the browser shape.
pub fn conflict_to_view(conflict: &Conflict) -> Result<crate::view::ConflictView, String> {
    conflict_view(conflict)
}

/// The action a donor currently expects, as an LBR action, for tests and
/// diagnostics.
pub fn current_action(game: &TnEGame) -> Option<Value> {
    let action = game.next_action();
    Some(match action {
        PlayerAction::Normal => serde_json::json!({"type": "normal"}),
        PlayerAction::TakeTreasure(positions) => serde_json::json!({
            "type": "treasure",
            "keepOptions": positions.into_iter().map(index_of).collect::<Vec<_>>(),
        }),
        PlayerAction::BuildMonument(pos, types) => serde_json::json!({
            "type": "monument",
            "at": index_of(pos),
            "types": types.into_iter().map(crate::view::monument_code).collect::<Vec<_>>(),
        }),
        PlayerAction::SelectLeader { .. } => serde_json::json!({"type": "warOrder"}),
        PlayerAction::AddSupport(colour) => serde_json::json!({
            "type": "support",
            "colour": crate::view::tile_letter(colour).ok()?,
        }),
    })
}

/// Translate one LBR action into the donor action the current pending state
/// expects.
pub fn to_donor_action_value(game: &TnEGame, action: &Value) -> Result<tne::game::Action, String> {
    use tne::game::{Action, PlayerAction, Tiles};

    let kind = action.get("type").and_then(Value::as_str).unwrap_or("");
    let pos = |value: &Value| -> Result<tne::game::Pos, String> {
        let index = value
            .get("pos")
            .and_then(Value::as_i64)
            .ok_or_else(|| "badAction".to_string())?;
        pos_of(index.max(0) as usize)
    };
    Ok(match kind {
        "placeTile" => Action::PlaceTile {
            pos: pos(action)?,
            tile_type: colour_tile(
                action
                    .get("colour")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "badColour".to_string())?,
            )?,
        },
        "placeLeader" => Action::PlaceLeader {
            pos: pos(action)?,
            leader: colour_leader(
                action
                    .get("colour")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "badColour".to_string())?,
            )?,
        },
        "withdrawLeader" => {
            let colour = action
                .get("colour")
                .and_then(Value::as_str)
                .ok_or_else(|| "badColour".to_string())?;
            let leader = colour_leader(colour)?;
            let player = game.next_player();
            let from = game
                .players
                .get(player)
                .get_leader(leader)
                .ok_or_else(|| "noLeader".to_string())?;
            Action::WithdrawLeader(from)
        }
        "catastrophe" => Action::PlaceCatastrophe(pos(action)?),
        "swap" => {
            let tiles = action
                .get("tiles")
                .ok_or_else(|| "badAction".to_string())?;
            let count = |colour: &str| -> Result<u8, String> {
                let value = tiles.get(colour).and_then(Value::as_i64).unwrap_or(0);
                u8::try_from(value).map_err(|_| "notEnoughTiles".to_string())
            };
            Action::ReplaceTile(Tiles {
                red: count("R")?,
                blue: count("B")?,
                green: count("G")?,
                black: count("K")?,
            })
        }
        "pass" => Action::Pass,
        "treasure" => {
            let keep = action
                .get("keep")
                .and_then(Value::as_i64)
                .ok_or_else(|| "badTreasure".to_string())?;
            Action::TakeTreasure(pos_of(keep.max(0) as usize)?)
        }
        "warOrder" => Action::WarSelectLeader(colour_leader(
            action
                .get("colour")
                .and_then(Value::as_str)
                .ok_or_else(|| "badColour".to_string())?,
        )?),
        "support" => {
            let count = action
                .get("count")
                .and_then(Value::as_i64)
                .ok_or_else(|| "badSupport".to_string())?;
            Action::AddSupport(u8::try_from(count).map_err(|_| "badSupport".to_string())?)
        }
        "monument" => {
            let build = action.get("build");
            if build.map(Value::is_null).unwrap_or(true) {
                Action::DeclineMonument
            } else {
                let kind = build
                    .and_then(|build| build.get("type"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| "badMonument".to_string())?;
                let monument = monument_of(kind)?;
                if let PlayerAction::BuildMonument(_, types) = game.next_action() {
                    if !types.contains(&monument) {
                        return Err("badMonument".into());
                    }
                }
                Action::BuildMonument(monument)
            }
        }
        _ => return Err("badAction".into()),
    })
}

/// Convert a donor action into the LBR vocabulary. Used by tests and by the
/// fallback path that lets the donor propose an action to the browser.
pub fn donor_action_to_lbr(game: &TnEGame, action: &tne::game::Action) -> Result<Value, String> {
    use tne::game::Action;
    Ok(match action {
        Action::PlaceTile { pos, tile_type } => json_action(
            "placeTile",
            crate::view::tile_letter(*tile_type)?,
            index_of(*pos) as i64,
        ),
        Action::PlaceLeader { pos, leader } => json_action(
            "placeLeader",
            crate::view::leader_letter(*leader)?,
            index_of(*pos) as i64,
        ),
        Action::WithdrawLeader(pos) => {
            let leader = game.board.get_leader(*pos);
            serde_json::json!({
                "type": "withdrawLeader",
                "colour": crate::view::leader_letter(leader)?,
            })
        }
        Action::PlaceCatastrophe(pos) => {
            serde_json::json!({"type": "catastrophe", "pos": index_of(*pos)})
        }
        Action::ReplaceTile(tiles) => serde_json::json!({
            "type": "swap",
            "tiles": {
                "R": tiles.red,
                "B": tiles.blue,
                "G": tiles.green,
                "K": tiles.black,
            },
        }),
        Action::Pass => serde_json::json!({"type": "pass"}),
        Action::TakeTreasure(pos) => {
            serde_json::json!({"type": "treasure", "keep": index_of(*pos)})
        }
        Action::WarSelectLeader(leader) => serde_json::json!({
            "type": "warOrder",
            "colour": crate::view::leader_letter(*leader)?,
        }),
        Action::AddSupport(count) => serde_json::json!({"type": "support", "count": count}),
        Action::BuildMonument(kind) => {
            let PlayerAction::BuildMonument(pos, _) = game.next_action() else {
                return Err("monument build without an offer".into());
            };
            serde_json::json!({
                "type": "monument",
                "build": {"at": index_of(pos), "type": crate::view::monument_code(*kind)},
            })
        }
        Action::DeclineMonument => serde_json::json!({"type": "monument", "build": null}),
    })
}

fn json_action(kind: &str, colour: &str, pos: i64) -> Value {
    serde_json::json!({"type": kind, "colour": colour, "pos": pos})
}
