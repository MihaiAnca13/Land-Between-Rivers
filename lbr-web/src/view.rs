//! LBR's JSON view over the donor engine.
//!
//! This module owns the client-facing state shape and the visibility rules.
//! It contains no game rules: the position and every move come from `TnEGame`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use tne::game::{
    Bitboard, Board, Conflict, GameState, Leader, MonumentType, Player, PlayerAction, PlayerState,
    TileType, Tiles, TnEGame, W,
};

pub const CELLS: usize = 176;
pub const RULES_VERSION: u32 = 3;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Bag {
    #[serde(rename = "R", default)]
    pub r: i32,
    #[serde(rename = "B", default)]
    pub b: i32,
    #[serde(rename = "G", default)]
    pub g: i32,
    #[serde(rename = "K", default)]
    pub k: i32,
}

impl Bag {
    pub fn get(&self, colour: &str) -> i32 {
        match colour {
            "R" => self.r,
            "B" => self.b,
            "G" => self.g,
            "K" => self.k,
            _ => 0,
        }
    }

    pub fn add(&mut self, colour: &str, amount: i32) {
        match colour {
            "R" => self.r += amount,
            "B" => self.b += amount,
            "G" => self.g += amount,
            "K" => self.k += amount,
            _ => {}
        }
    }

    pub fn total(&self) -> i32 {
        self.r + self.b + self.g + self.k
    }

    pub fn from_tiles(tiles: Tiles) -> Self {
        Bag {
            r: tiles.red as i32,
            b: tiles.blue as i32,
            g: tiles.green as i32,
            k: tiles.black as i32,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct LeaderCell {
    pub s: i32,
    pub c: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct LeaderSlots {
    #[serde(rename = "R", default)]
    pub r: Option<i32>,
    #[serde(rename = "B", default)]
    pub b: Option<i32>,
    #[serde(rename = "G", default)]
    pub g: Option<i32>,
    #[serde(rename = "K", default)]
    pub k: Option<i32>,
}

impl LeaderSlots {
    pub fn set(&mut self, colour: &str, value: Option<i32>) {
        match colour {
            "R" => self.r = value,
            "B" => self.b = value,
            "G" => self.g = value,
            "K" => self.k = value,
            _ => {}
        }
    }

    pub fn get(&self, colour: &str) -> Option<i32> {
        match colour {
            "R" => self.r,
            "B" => self.b,
            "G" => self.g,
            "K" => self.k,
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PlayerView {
    #[serde(default)]
    pub hand: Bag,
    #[serde(default)]
    pub score: Bag,
    #[serde(default)]
    pub treasures: i32,
    #[serde(default)]
    pub catastrophes: i32,
    #[serde(default)]
    pub leaders: LeaderSlots,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MonumentView {
    pub t: String,
    pub at: i32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct OfferView {
    pub at: i32,
    pub types: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PendingView {
    pub kind: String,
    pub seat: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(rename = "keepOptions", default, skip_serializing_if = "Vec::is_empty")]
    pub keep_options: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<OfferView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i32>,
    #[serde(rename = "takeCount", default, skip_serializing_if = "Option::is_none")]
    pub take_count: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ConflictView {
    pub colour: String,
    pub attacker: i32,
    #[serde(rename = "attackerPos")]
    pub attacker_pos: i32,
    pub defender: i32,
    #[serde(rename = "defenderPos")]
    pub defender_pos: i32,
    #[serde(rename = "attackerSupport", default)]
    pub attacker_support: i32,
    #[serde(rename = "defenderSupport", default)]
    pub defender_support: i32,
    #[serde(rename = "attackerSent", default)]
    pub attacker_sent: bool,
    #[serde(rename = "defenderSent", default)]
    pub defender_sent: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WarView {
    pub at: i32,
    #[serde(rename = "placedColour")]
    pub placed_colour: String,
    pub conflicts: Vec<ConflictView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StandingRow {
    pub seat: i32,
    pub score: i32,
    pub treasures: i32,
    pub total: i32,
    pub scores: Bag,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Standings {
    pub rows: Vec<StandingRow>,
    pub winners: Vec<i32>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct ReplayStep {
    pub seat: i32,
    pub action: Value,
}

/// The saved LBR position.
///
/// Public fields are exactly the client schema. `engine`, `replay` and `rng`
/// are private and stripped by [`project`].
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct View {
    #[serde(default = "default_version")]
    pub v: u32,
    #[serde(rename = "numSeats")]
    pub num_seats: u8,
    #[serde(default = "default_map")]
    pub map: String,
    #[serde(rename = "finishRound", default)]
    pub finish_round: bool,
    #[serde(default)]
    pub tiles: Vec<u8>,
    #[serde(default)]
    pub leaders: Vec<Option<LeaderCell>>,
    #[serde(default)]
    pub treasures: Vec<bool>,
    #[serde(default)]
    pub catastrophes: Vec<bool>,
    #[serde(default = "minus_one")]
    pub unification: i32,
    #[serde(default)]
    pub monuments: Vec<MonumentView>,
    #[serde(rename = "availableMonuments", default)]
    pub available_monuments: Vec<String>,
    #[serde(default)]
    pub players: Vec<PlayerView>,
    #[serde(default)]
    pub bag: Bag,
    #[serde(rename = "bagCount", default, skip_serializing_if = "Option::is_none")]
    pub bag_count: Option<i32>,
    #[serde(rename = "activeSeat", default)]
    pub active_seat: u8,
    #[serde(rename = "actionsUsed", default)]
    pub actions_used: u8,
    #[serde(rename = "turnNumber", default = "default_turn")]
    pub turn_number: u32,
    #[serde(default)]
    pub pending: Option<PendingView>,
    #[serde(rename = "followUp", default)]
    pub follow_up: Option<Value>,
    #[serde(default)]
    pub war: Option<WarView>,
    #[serde(default)]
    pub revolt: Option<ConflictView>,
    #[serde(rename = "gameOver", default)]
    pub game_over: bool,
    #[serde(default)]
    pub standings: Option<Standings>,
    #[serde(default)]
    pub history: Vec<Value>,
    #[serde(
        rename = "displayNames",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub display_names: Option<Value>,
    #[serde(
        rename = "lastActionID",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub last_action_id: Option<String>,

    /// Private action log used to rebuild replay positions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replay: Vec<ReplayStep>,
    /// Private deal seed. Native saves keep it for replay; a projected browser
    /// position never contains it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Private donor RNG state. Present for tests and native saves, never in a
    /// projected browser position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rng: Option<u64>,
    /// Donor starting seat, needed to reconstruct the finish-round rule.
    #[serde(rename = "startPlayer", default, skip_serializing_if = "Option::is_none")]
    pub start_player: Option<u8>,
}

fn default_version() -> u32 {
    RULES_VERSION
}

fn default_map() -> String {
    "default".to_string()
}

fn default_turn() -> u32 {
    1
}

fn minus_one() -> i32 {
    -1
}

impl View {
    pub fn empty(num_seats: u8, map: &str, finish_round: bool) -> Self {
        View {
            v: RULES_VERSION,
            num_seats,
            map: map.to_string(),
            finish_round,
            tiles: vec![0; CELLS],
            leaders: vec![None; CELLS],
            treasures: vec![false; CELLS],
            catastrophes: vec![false; CELLS],
            unification: -1,
            monuments: Vec::new(),
            available_monuments: Vec::new(),
            players: Vec::new(),
            bag: Bag::default(),
            bag_count: None,
            active_seat: 0,
            actions_used: 0,
            turn_number: 1,
            pending: None,
            follow_up: None,
            war: None,
            revolt: None,
            game_over: false,
            standings: None,
            history: Vec::new(),
            display_names: None,
            last_action_id: None,
            replay: Vec::new(),
            seed: None,
            rng: None,
            start_player: None,
        }
    }
}

pub fn current_actor(state: &View) -> i32 {
    state
        .pending
        .as_ref()
        .map(|pending| pending.seat)
        .unwrap_or(state.active_seat as i32)
}

pub fn project(state: &View, pov: i32, visible_seats: &[i32], reveal_scores: bool) -> View {
    let mut out = state.clone();
    out.bag = Bag::default();
    out.bag_count = Some(state.bag.total());
    out.rng = None;
    out.seed = None;
    out.replay.clear();
    out.last_action_id = None;
    for (seat, player) in out.players.iter_mut().enumerate() {
        let visible = visible_seats.contains(&(seat as i32));
        if !visible {
            player.hand = Bag::default();
        }
        if !(out.game_over || reveal_scores || seat as i32 == pov || visible) {
            player.score = Bag::default();
            player.treasures = 0;
        }
    }
    redact_history(&mut out.history);
    out
}

pub fn redact_history(history: &mut [Value]) {
    for entry in history.iter_mut() {
        if let Some(object) = entry.as_object_mut() {
            object.remove("h");
            object.remove("d");
        }
    }
}

pub fn conflict_standing(state: &View, pending: &PendingView) -> Option<Value> {
    let (colour, conflict, attacker_base, defender_base) = match pending.kind.as_str() {
        "revoltSupport" => {
            let conflict = state.revolt.clone()?;
            let attacker_base = adjacent_temples(state, conflict.attacker_pos);
            let defender_base = adjacent_temples(state, conflict.defender_pos);
            ("R".to_string(), conflict, attacker_base, defender_base)
        }
        "warSupport" => {
            let colour = pending.colour.clone()?;
            let conflict = state
                .war
                .as_ref()?
                .conflicts
                .iter()
                .find(|conflict| conflict.colour == colour)?
                .clone();
            let attacker_base = count_colour_in_kingdom(state, conflict.attacker_pos, &colour, true);
            let defender_base = count_colour_in_kingdom(state, conflict.defender_pos, &colour, true);
            (colour, conflict, attacker_base, defender_base)
        }
        _ => return None,
    };
    let attacker_total = attacker_base + conflict.attacker_support;
    let defender_total = defender_base + conflict.defender_support;
    let winner_if_now = if attacker_total > defender_total {
        conflict.attacker
    } else {
        conflict.defender
    };
    Some(json!({
        "colour": colour,
        "attacker": conflict.attacker,
        "defender": conflict.defender,
        "attackerBase": attacker_base,
        "defenderBase": defender_base,
        "attackerSupport": conflict.attacker_support,
        "defenderSupport": conflict.defender_support,
        "attackerTotal": attacker_total,
        "defenderTotal": defender_total,
        "winnerIfNow": winner_if_now,
    }))
}

fn adjacent_temples(state: &View, pos: i32) -> i32 {
    if pos < 0 || pos as usize >= CELLS {
        return 0;
    }
    let mut count = 0;
    for neighbour in neighbours(pos as usize) {
        if state.tiles.get(neighbour).copied().unwrap_or(0) == 1 {
            count += 1;
        }
    }
    count
}

fn count_colour_in_kingdom(state: &View, pos: i32, colour: &str, exclude_unification: bool) -> i32 {
    if pos < 0 || pos as usize >= CELLS {
        return 0;
    }
    let code = colour_code(colour);
    let ignore = if exclude_unification {
        state.unification
    } else {
        -1
    };
    let mut visited = vec![false; CELLS];
    let mut stack = vec![pos as usize];
    let mut count = 0;
    while let Some(index) = stack.pop() {
        if visited[index] || index as i32 == ignore {
            continue;
        }
        let tile = state.tiles.get(index).copied().unwrap_or(0);
        if tile == 0 || tile == 5 || state.catastrophes.get(index).copied().unwrap_or(false) {
            continue;
        }
        visited[index] = true;
        if tile == code {
            count += 1;
        }
        for neighbour in neighbours(index) {
            if !visited[neighbour] {
                stack.push(neighbour);
            }
        }
    }
    count
}

fn colour_code(colour: &str) -> u8 {
    match colour {
        "R" => 1,
        "B" => 2,
        "G" => 3,
        "K" => 4,
        _ => 0,
    }
}

fn neighbours(index: usize) -> Vec<usize> {
    let row = index / W;
    let col = index % W;
    let mut out = Vec::with_capacity(4);
    if row > 0 {
        out.push(index - W);
    }
    if row + 1 < 11 {
        out.push(index + W);
    }
    if col > 0 {
        out.push(index - 1);
    }
    if col + 1 < W {
        out.push(index + 1);
    }
    out
}

pub fn compute_standings(state: &View) -> Standings {
    let mut rows: Vec<StandingRow> = state
        .players
        .iter()
        .enumerate()
        .map(|(seat, player)| {
            let scores = scores_after_treasures(player);
            StandingRow {
                seat: seat as i32,
                score: scores.r.min(scores.b).min(scores.g).min(scores.k),
                treasures: player.treasures,
                total: player.score.total(),
                scores,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.treasures.cmp(&a.treasures))
            .then(b.total.cmp(&a.total))
            .then(a.seat.cmp(&b.seat))
    });
    let winners = if state.num_seats == 2 {
        if rows.len() == 2 && rows[0].score == rows[1].score {
            Vec::new()
        } else {
            rows.first().map(|row| vec![row.seat]).unwrap_or_default()
        }
    } else {
        rows.first().map(|row| vec![row.seat]).unwrap_or_default()
    };
    Standings { rows, winners }
}

pub fn scores_after_treasures(player: &PlayerView) -> Bag {
    let mut scores = player.score;
    for _ in 0..player.treasures.max(0) {
        let mut lowest = "R";
        for colour in ["R", "B", "G", "K"] {
            if scores.get(colour) < scores.get(lowest) {
                lowest = colour;
            }
        }
        scores.add(lowest, 1);
    }
    scores
}

/* ------------------------------------------------------------------ */
/* Donor -> view                                                       */
/* ------------------------------------------------------------------ */

pub struct Meta<'a> {
    pub map: &'a str,
    pub finish_round: bool,
    pub turn_number: u32,
    pub history: Vec<Value>,
    pub display_names: Option<Value>,
    pub last_action_id: Option<String>,
    pub replay: Vec<ReplayStep>,
    pub seed: Option<u64>,
    pub include_rng: bool,
}

pub fn from_game(game: &TnEGame, meta: Meta) -> Result<View, String> {
    let mut state = View::empty(game.num_players, meta.map, meta.finish_round);
    state.turn_number = meta.turn_number;
    state.history = meta.history;
    state.display_names = meta.display_names;
    state.last_action_id = meta.last_action_id;
    state.replay = meta.replay;
    state.seed = meta.seed;
    state.start_player = game.start_player.index().map(|index| index as u8);
    if meta.include_rng {
        state.rng = Some(game.rng.0);
    }

    let board = &game.board;
    for index in 0..CELLS {
        let pos = pos_of(index)?;
        if board.get_monument(pos) {
            state.tiles[index] = 5;
        } else {
            state.tiles[index] = match board.get_tile_type(pos) {
                TileType::Empty => 0,
                TileType::Red => 1,
                TileType::Blue => 2,
                TileType::Green => 3,
                TileType::Black => 4,
            };
        }
        if board.get_treasure(pos) {
            state.treasures[index] = true;
        }
        if board.get_catastrophe(pos) {
            state.catastrophes[index] = true;
        }
        let leader = board.get_leader(pos);
        if leader != Leader::None {
            let owner = board.get_player(pos);
            if owner != Player::None {
                state.leaders[index] = Some(LeaderCell {
                    s: owner.index().unwrap_or(0) as i32,
                    c: leader_letter(leader)?.to_string(),
                });
            }
        }
    }
    state.unification = board
        .unification_tile
        .map(index_of)
        .map(|index| index as i32)
        .unwrap_or(-1);
    state.monuments = game
        .monuments
        .iter()
        .map(|monument| MonumentView {
            t: monument_code(monument.monument_type).to_string(),
            at: index_of(monument.pos_top_left) as i32,
        })
        .collect();
    state.available_monuments = game
        .available_monuments
        .iter()
        .map(|kind| monument_code(*kind).to_string())
        .collect();
    state.players = (0..game.num_players as usize)
        .map(|seat| player_view(&game.players.0[seat]))
        .collect();
    state.bag = Bag::from_tiles(game.bag);
    state.bag_count = Some(game.bag.sum() as i32);
    state.active_seat = game.turn_player().index().unwrap_or(0) as u8;
    state.actions_used = 2u8.saturating_sub(normal_actions_left(game).min(2) as u8);
    state.pending = pending_view(game)?;
    state.war = war_view(game)?;
    state.revolt = revolt_view(game)?;
    state.game_over = game.state.is_empty();
    if state.game_over {
        state.standings = Some(standings_from_game(game));
    }
    Ok(state)
}

fn player_view(player: &PlayerState) -> PlayerView {
    PlayerView {
        hand: Bag {
            r: player.hand_red as i32,
            b: player.hand_blue as i32,
            g: player.hand_green as i32,
            k: player.hand_black as i32,
        },
        score: Bag {
            r: player.score_red as i32,
            b: player.score_blue as i32,
            g: player.score_green as i32,
            k: player.score_black as i32,
        },
        treasures: player.score_treasure as i32,
        catastrophes: player.num_catastrophes as i32,
        leaders: LeaderSlots {
            r: player.placed_red_leader.map(|pos| index_of(pos) as i32),
            b: player.placed_blue_leader.map(|pos| index_of(pos) as i32),
            g: player.placed_green_leader.map(|pos| index_of(pos) as i32),
            k: player.placed_black_leader.map(|pos| index_of(pos) as i32),
        },
    }
}

pub fn normal_actions_left(game: &TnEGame) -> usize {
    let turn = game.turn_player();
    game.play_action_stack
        .iter()
        .filter(|(player, action)| *player == turn && *action == PlayerAction::Normal)
        .count()
}

pub fn pending_view(game: &TnEGame) -> Result<Option<PendingView>, String> {
    let Some(state) = game.state.last() else {
        return Ok(None);
    };
    if game.play_action_stack.is_empty() {
        return Ok(None);
    }
    let seat = game.next_player().index().unwrap_or(0) as i32;
    let pending = match state {
        GameState::Normal => return Ok(None),
        GameState::TakeTreasure => {
            let PlayerAction::TakeTreasure(positions) = game.next_action() else {
                return Err("treasure state without a treasure choice".into());
            };
            let max_distance = positions
                .iter()
                .map(|pos| game.board.edge_distance(*pos))
                .max()
                .unwrap_or(0);
            let keep_options = positions
                .iter()
                .filter(|pos| game.board.edge_distance(**pos) == max_distance)
                .map(|pos| index_of(*pos) as i32)
                .collect::<Vec<_>>();
            PendingView {
                kind: "treasure".into(),
                seat,
                colour: None,
                keep_options,
                offers: Vec::new(),
                at: positions.first().map(|pos| index_of(*pos) as i32),
                take_count: Some(positions.len().saturating_sub(1) as i32),
                stage: None,
            }
        }
        GameState::BuildMonument => {
            let PlayerAction::BuildMonument(pos, types) = game.next_action() else {
                return Err("monument state without an offer".into());
            };
            PendingView {
                kind: "monument".into(),
                seat,
                colour: Some(tile_letter(game.board.get_tile_type(pos))?.to_string()),
                keep_options: Vec::new(),
                offers: vec![OfferView {
                    at: index_of(pos) as i32,
                    types: types.into_iter().map(|kind| monument_code(kind).to_string()).collect(),
                }],
                at: Some(index_of(pos) as i32),
                take_count: None,
                stage: None,
            }
        }
        GameState::WarSelectLeader => {
            let war = game
                .external_conflict
                .as_ref()
                .ok_or("warOrder without a war")?;
            if let [conflict] = war.conflicts.as_slice() {
                // With one colour there is no order to choose. The old LBR
                // rules streamlined this by going straight to support.
                PendingView {
                    kind: "warSupport".into(),
                    seat: conflict.attacker.index().unwrap_or(0) as i32,
                    colour: Some(leader_letter(conflict.conflict_leader)?.to_string()),
                    keep_options: Vec::new(),
                    offers: Vec::new(),
                    at: Some(index_of(war.unification_tile_pos) as i32),
                    take_count: None,
                    stage: None,
                }
            } else {
                PendingView {
                    kind: "warOrder".into(),
                    seat,
                    colour: war
                        .conflicts
                        .first()
                        .map(|conflict| leader_letter(conflict.conflict_leader).map(str::to_string))
                        .transpose()?,
                    keep_options: Vec::new(),
                    offers: Vec::new(),
                    at: Some(index_of(war.unification_tile_pos) as i32),
                    take_count: None,
                    stage: None,
                }
            }
        }
        GameState::AddSupport => {
            let PlayerAction::AddSupport(colour) = game.next_action() else {
                return Err("support state without a support colour".into());
            };
            PendingView {
                kind: if game.internal_conflict.is_some() {
                    "revoltSupport".into()
                } else {
                    "warSupport".into()
                },
                seat,
                colour: Some(tile_letter(colour)?.to_string()),
                keep_options: Vec::new(),
                offers: Vec::new(),
                at: None,
                take_count: None,
                stage: None,
            }
        }
    };
    Ok(Some(pending))
}

pub fn war_view(game: &TnEGame) -> Result<Option<WarView>, String> {
    let Some(war) = &game.external_conflict else {
        return Ok(None);
    };
    Ok(Some(WarView {
        at: index_of(war.unification_tile_pos) as i32,
        placed_colour: tile_letter(war.unification_tile_type)?.to_string(),
        conflicts: war
            .conflicts
            .iter()
            .map(conflict_view)
            .collect::<Result<Vec<_>, _>>()?,
    }))
}

pub fn revolt_view(game: &TnEGame) -> Result<Option<ConflictView>, String> {
    game.internal_conflict
        .as_ref()
        .map(conflict_view)
        .transpose()
}

pub fn conflict_view(conflict: &Conflict) -> Result<ConflictView, String> {
    Ok(ConflictView {
        colour: leader_letter(conflict.conflict_leader)?.to_string(),
        attacker: conflict.attacker.index().unwrap_or(0) as i32,
        attacker_pos: index_of(conflict.attacker_pos) as i32,
        defender: conflict.defender.index().unwrap_or(0) as i32,
        defender_pos: index_of(conflict.defender_pos) as i32,
        attacker_support: conflict.attacker_support as i32,
        defender_support: conflict.defender_support as i32,
        attacker_sent: conflict.attacker_sent_support,
        defender_sent: conflict.defender_sent_support,
    })
}

pub fn standings_from_game(game: &TnEGame) -> Standings {
    let mut rows: Vec<StandingRow> = game
        .standings()
        .into_iter()
        .map(|(player, _score)| {
            let seat = player.index().unwrap_or(0);
            let player_state = &game.players.0[seat];
            let values = player_state.scores_after_treasures();
            StandingRow {
                seat: seat as i32,
                score: player_state.calculate_score() as i32,
                treasures: player_state.score_treasure as i32,
                total: (player_state.score_red
                    + player_state.score_blue
                    + player_state.score_green
                    + player_state.score_black) as i32,
                scores: Bag {
                    r: values[0] as i32,
                    b: values[1] as i32,
                    g: values[2] as i32,
                    k: values[3] as i32,
                },
            }
        })
        .collect();
    // `standings()` is already sorted; keep the order and derive the winner.
    let winner = game.winner();
    let winners = if winner == Player::None {
        Vec::new()
    } else {
        winner.index().map(|seat| vec![seat as i32]).unwrap_or_default()
    };
    rows.shrink_to_fit();
    Standings { rows, winners }
}

/* ------------------------------------------------------------------ */
/* Helpers                                                             */
/* ------------------------------------------------------------------ */

pub fn pos_of(index: usize) -> Result<tne::game::Pos, String> {
    if index >= CELLS {
        return Err(format!("cell {index} is off the board"));
    }
    Ok(tne::game::Pos {
        x: (index / W) as u8,
        y: (index % W) as u8,
    })
}

pub fn index_of(pos: tne::game::Pos) -> usize {
    pos.x as usize * W + pos.y as usize
}

pub fn player_of(seat: i32) -> Result<Player, String> {
    let player = Player::from_index(seat.max(0) as usize);
    if player == Player::None || seat < 0 {
        return Err(format!("seat {seat} is not a player"));
    }
    Ok(player)
}

pub fn colour_tile(letter: &str) -> Result<TileType, String> {
    match letter {
        "R" => Ok(TileType::Red),
        "B" => Ok(TileType::Blue),
        "G" => Ok(TileType::Green),
        "K" => Ok(TileType::Black),
        other => Err(format!("unknown colour {other}")),
    }
}

pub fn colour_leader(letter: &str) -> Result<Leader, String> {
    match letter {
        "R" => Ok(Leader::Red),
        "B" => Ok(Leader::Blue),
        "G" => Ok(Leader::Green),
        "K" => Ok(Leader::Black),
        other => Err(format!("unknown colour {other}")),
    }
}

pub fn tile_letter(tile: TileType) -> Result<&'static str, String> {
    match tile {
        TileType::Red => Ok("R"),
        TileType::Blue => Ok("B"),
        TileType::Green => Ok("G"),
        TileType::Black => Ok("K"),
        TileType::Empty => Err("empty tile has no colour".into()),
    }
}

pub fn leader_letter(leader: Leader) -> Result<&'static str, String> {
    match leader {
        Leader::Red => Ok("R"),
        Leader::Blue => Ok("B"),
        Leader::Green => Ok("G"),
        Leader::Black => Ok("K"),
        Leader::None => Err("no leader has no colour".into()),
    }
}

pub fn monument_type(code: &str) -> Result<MonumentType, String> {
    match code {
        "RG" => Ok(MonumentType::RedGreen),
        "RB" => Ok(MonumentType::RedBlue),
        "GB" => Ok(MonumentType::GreenBlue),
        "KR" => Ok(MonumentType::BlackRed),
        "KG" => Ok(MonumentType::BlackGreen),
        "KB" => Ok(MonumentType::BlackBlue),
        other => Err(format!("unknown monument {other}")),
    }
}

pub fn monument_code(monument: MonumentType) -> &'static str {
    match monument {
        MonumentType::RedGreen => "RG",
        MonumentType::RedBlue => "RB",
        MonumentType::GreenBlue => "GB",
        MonumentType::BlackRed => "KR",
        MonumentType::BlackGreen => "KG",
        MonumentType::BlackBlue => "KB",
    }
}

pub fn count_in_kingdom(board: &Board, at: tne::game::Pos, colour: TileType, unification: Option<tne::game::Pos>) -> u8 {
    let kingdom = board.find_kingdom_excluding(at, unification);
    let tiles: Bitboard = match colour {
        TileType::Red => board.red_tiles,
        TileType::Blue => board.blue_tiles,
        TileType::Green => board.green_tiles,
        TileType::Black => board.black_tiles,
        TileType::Empty => Bitboard::new(),
    };
    (kingdom.map & tiles).count_ones()
}

pub fn board_adjacent_temples(board: &Board, at: tne::game::Pos) -> u8 {
    (at.neighbors() & board.red_tiles).count_ones()
}

