//! Domain-specific evaluation, heuristic action priors and the factorized
//! action view used by the PUCT agent.
//!
//! PRD refs: 003 §2 (factorization), §3 (priors), §6 (evaluator).

use crate::game::{Action, Leader, Player, Pos, TileType, Tiles, TnEGame, W, H};

/// Factorized view of an action: `(kind, position, colour, magnitude)`.
///
/// The engine consumes `Action`; the agent scores/priors actions through this
/// view so priors can be grouped and ties broken deterministically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Factor {
    pub kind: ActionKind,
    pub pos: Option<Pos>,
    pub colour: Option<TileType>,
    pub magnitude: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionKind {
    PlaceTile,
    PlaceLeader,
    WithdrawLeader,
    PlaceCatastrophe,
    TakeTreasure,
    BuildMonument,
    DeclineMonument,
    WarSelectLeader,
    AddSupport,
    ReplaceTile,
    Pass,
}

impl Factor {
    /// Deterministic key for tie-breaking and indexing.
    pub fn key(&self) -> u32 {
        let kind = self.kind as u32;
        let pos = self
            .pos
            .map(|p| (p.x as u32) * W as u32 + p.y as u32)
            .unwrap_or(0);
        let colour = match self.colour {
            Some(TileType::Blue) => 1,
            Some(TileType::Green) => 2,
            Some(TileType::Red) => 3,
            Some(TileType::Black) => 4,
            _ => 0,
        };
        ((kind * (H as u32 * W as u32 + 1) + pos) * 5 + colour) * 8 + self.magnitude as u32
    }
}

impl From<&Action> for Factor {
    fn from(a: &Action) -> Self {
        match *a {
            Action::PlaceTile { pos, tile_type } => Factor {
                kind: ActionKind::PlaceTile,
                pos: Some(pos),
                colour: Some(tile_type),
                magnitude: 0,
            },
            Action::PlaceLeader { pos, leader } => Factor {
                kind: ActionKind::PlaceLeader,
                pos: Some(pos),
                colour: Some(leader.as_tile_type()),
                magnitude: 0,
            },
            Action::WithdrawLeader(pos) => Factor {
                kind: ActionKind::WithdrawLeader,
                pos: Some(pos),
                colour: None,
                magnitude: 0,
            },
            Action::PlaceCatastrophe(pos) => Factor {
                kind: ActionKind::PlaceCatastrophe,
                pos: Some(pos),
                colour: None,
                magnitude: 0,
            },
            Action::TakeTreasure(pos) => Factor {
                kind: ActionKind::TakeTreasure,
                pos: Some(pos),
                colour: None,
                magnitude: 0,
            },
            Action::BuildMonument(m) => Factor {
                kind: ActionKind::BuildMonument,
                pos: None,
                colour: None,
                magnitude: m as u8,
            },
            Action::DeclineMonument => Factor {
                kind: ActionKind::DeclineMonument,
                pos: None,
                colour: None,
                magnitude: 0,
            },
            Action::WarSelectLeader(l) => Factor {
                kind: ActionKind::WarSelectLeader,
                pos: None,
                colour: Some(l.as_tile_type()),
                magnitude: 0,
            },
            Action::AddSupport(n) => Factor {
                kind: ActionKind::AddSupport,
                pos: None,
                colour: None,
                magnitude: n,
            },
            Action::ReplaceTile(_) => Factor {
                kind: ActionKind::ReplaceTile,
                pos: None,
                colour: None,
                magnitude: 0,
            },
            Action::Pass => Factor {
                kind: ActionKind::Pass,
                pos: None,
                colour: None,
                magnitude: 0,
            },
        }
    }
}

/// Weights for the domain evaluator. Kept plain so callers can build
/// alternate "personalities" for map validation (PRD 004 §7).
#[derive(Clone, Copy, Debug)]
pub struct EvalWeights {
    pub min_score: f32,
    pub score_sum: f32,
    pub treasure: f32,
    pub leaders: f32,
    pub balance: f32,
    pub kingdom: f32,
    pub monument: f32,
    pub conflict: f32,
    pub endgame: f32,
    pub scale: f32,
}

impl Default for EvalWeights {
    fn default() -> Self {
        EvalWeights {
            min_score: 8.0,
            score_sum: 0.6,
            treasure: 1.5,
            leaders: 0.6,
            balance: 0.8,
            kingdom: 0.2,
            monument: 2.0,
            conflict: 0.4,
            endgame: 2.0,
            scale: 6.0,
        }
    }
}

/// Domain-specific evaluator producing a per-player utility vector in `[0,1]`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DomainEvaluator {
    pub weights: EvalWeights,
}

impl DomainEvaluator {
    pub fn new() -> Self {
        Self {
            weights: EvalWeights::default(),
        }
    }

    pub fn with_weights(weights: EvalWeights) -> Self {
        Self { weights }
    }

    /// Raw (unnormalised) heuristic value for one player.
    ///
    /// Delegates to the engine's tuned per-player heuristic
    /// (`PlayerState::get_eval`), which is stronger than a hand-rolled blend.
    /// `EvalWeights.min_score` scales overall sharpness so alternate
    /// "personalities" remain possible.
    fn raw_utility(&self, state: &TnEGame, player: Player) -> f32 {
        let ps = state.players.get(player);
        let base = ps.get_eval(state) as f32;
        base * (self.weights.min_score / 8.0).max(0.1)
    }

    #[allow(dead_code)]
    fn raw_utility_domain(&self, state: &TnEGame, player: Player) -> f32 {
        let w = &self.weights;
        let ps = state.players.get(player);
        let mut s = 0.0;

        let min_score = ps.calculate_score() as f32;
        let scores = [ps.score_red, ps.score_blue, ps.score_green, ps.score_black];
        let max_c = scores.iter().copied().max().unwrap_or(0) as f32;

        s += min_score * w.min_score;
        s += ps.score_sum() as f32 * w.score_sum;
        s += ps.score_treasure as f32 * w.treasure;

        // Balance: penalise a wide spread between best and worst colour.
        s -= (max_c - min_score) * w.balance;

        // Leaders: presence + adjacency to temples (revolt defence).
        let connectable = state.board.connectable_bitboard();
        let mut visited = crate::game::Bitboard::new();
        for leader in [Leader::Red, Leader::Blue, Leader::Green, Leader::Black] {
            if let Some(pos) = ps.get_leader(leader) {
                s += w.leaders;
                let nearby_red = (pos.neighbors() & state.board.red_tiles).count_ones();
                s += nearby_red as f32 * w.conflict;
                if !visited.get(pos) {
                    let kmap = state.board.find_kingdom_map_fast(pos, connectable);
                    visited |= kmap;
                    s += kmap.count_ones() as f32 * w.kingdom;
                    if leader == Leader::Green {
                        let treasures = (kmap & state.board.treasures).count_ones();
                        s += treasures as f32 * w.treasure * 2.0;
                    }
                }
            }
        }

        // Monument control: matching leaders inside the monument kingdom.
        for m in &state.monuments {
            let kmap = state
                .board
                .find_kingdom_map_fast(m.pos_top_left, connectable);
            for leader in m.monument_type.unpack() {
                if let Some(pos) = ps.get_leader(leader) {
                    if kmap.get(pos) {
                        s += w.monument;
                    }
                }
            }
        }

        // Conflict readiness: same-colour tiles in hand (red for revolts).
        s += (ps.hand_red.min(4) as f32) * w.conflict;
        for leader in [Leader::Red, Leader::Blue, Leader::Green, Leader::Black] {
            if ps.get_leader(leader).is_some() {
                s += (ps.get_hand(leader.as_tile_type()).min(4) as f32) * w.conflict * 0.5;
            }
        }

        // Endgame: bag scarcity sharpens the value of final scoring.
        let bag_total = state.bag().sum() as f32;
        if bag_total < 24.0 {
            s += min_score * w.endgame;
        }

        s
    }

    /// Per-player utility vector in `[0,1]`, indexed by seat.
    ///
    /// Uses a logistic squash of each player's value against the field mean, so
    /// values are comparable across player counts.
    pub fn utility_vector(&self, state: &TnEGame) -> [f32; 4] {
        let n = state.num_players as usize;
        let raw: Vec<f32> = (0..n)
            .map(|i| self.raw_utility(state, Player::from_index(i)))
            .collect();
        let mean = raw.iter().sum::<f32>() / n.max(1) as f32;
        // Graded, margin-scaled utility in (0,1): a smooth monotone map of each
        // player's margin over the field. (Min-max was binary for 2p and gave
        // the search no gradient — the agent played ~randomly.)
        let mad = raw.iter().map(|r| (r - mean).abs()).sum::<f32>() / n.max(1) as f32;
        let k = mad.max(1.0);
        let mut u = [0.5f32; 4];
        for i in 0..n {
            u[i] = 0.5 + 0.5 * ((raw[i] - mean) / k).tanh();
        }
        u
    }

    /// Terminal utility vector: winner 1.0, losers 0.0, ties split evenly.
    pub fn terminal_vector(state: &TnEGame) -> [f32; 4] {
        let n = state.num_players as usize;
        let mut u = [0.0f32; 4];
        if n == 0 {
            return u;
        }
        let standings = state.standings();
        let top = standings.first().map(|(_, s)| *s).unwrap_or(0);
        let winners: Vec<Player> = standings
            .iter()
            .filter(|(_, s)| *s == top)
            .map(|(p, _)| *p)
            .collect();
        let share = 1.0 / winners.len() as f32;
        for w in winners {
            if let Some(i) = w.index() {
                u[i] = share;
            }
        }
        u
    }
}

/// Heuristic prior weights for candidate actions, from the perspective of the
/// player to move. Higher = more promising. Unnormalised.
pub fn prior_weights(state: &TnEGame, actions: &[Action]) -> Vec<f32> {
    let actor = state.next_player();
    let ps = state.players.get(actor);
    let scores = [ps.score_red, ps.score_blue, ps.score_green, ps.score_black];
    let min_color = *scores.iter().min().unwrap();
    let connectable = state.board.connectable_bitboard();

    actions
        .iter()
        .map(|a| {
            let mut w: f32 = 1.0;
            match *a {
                Action::PlaceTile { pos, tile_type } => {
                    // Does this tile fall into a kingdom led by us / by an
                    // opponent? Reward scoring our weakest colour; reward
                    // denial of an opponent's score.
                    let leader = tile_type.as_leader_via_type();
                    let neighbours = pos.neighbors();
                    let our_kingdom = ps
                        .get_leader(leader)
                        .map(|lp| state.board.find_kingdom_map_fast(lp, connectable))
                        .filter(|k| (neighbours & *k).count_ones() > 0);

                    let our_score = leader_score(ps, tile_type);
                    w += 10.0;
                    if our_kingdom.is_some() {
                        w += 8.0;
                        if our_score == min_color {
                            w += 8.0; // improves weakest colour
                        }
                    }
                    // Denial: tile lands next to an opponent kingdom.
                    if let Some(opp) = any_opponent_kingdom_adjacent(state, pos) {
                        let _ = opp;
                        w += 1.0;
                    }
                    if tile_type == TileType::Red {
                        w += 1.0; // temple utility (leader support/defence)
                    }
                }
                Action::PlaceLeader { pos, leader } => {
                    if ps.get_leader(leader).is_some() {
                        w -= 2.0;
                    } else {
                        w += 4.0;
                        if leader_score(ps, leader.as_tile_type()) == min_color {
                            w += 3.0; // shore up weakest colour
                        }
                        let nearby_red = (pos.neighbors() & state.board.red_tiles).count_ones();
                        w += nearby_red as f32 * 1.0;
                        let kmap = state.board.find_kingdom_map_fast(pos, connectable);
                        w += kmap.count_ones() as f32 * 0.2;
                    }
                }
                Action::WithdrawLeader(_) => w -= 5.0,
                Action::PlaceCatastrophe(pos) => {
                    w += 3.0;
                    // Disrupting a monument or an enemy leader is valuable.
                    for m in &state.monuments {
                        if m.pos_top_left.manhattan_distance(pos) <= 2 {
                            w += 4.0;
                        }
                    }
                }
                Action::TakeTreasure(_) => w += 8.0,
                Action::BuildMonument(_) => w += 5.0,
                Action::DeclineMonument => w -= 1.0,
                Action::WarSelectLeader(_) | Action::AddSupport(_) => {
                    // Conflict actions: weight by local material swing.
                    w += conflict_prior(state, actor);
                }
                Action::ReplaceTile(_) => w += 0.5,
                Action::Pass => w -= 2.0,
            }
            w.max(0.001)
        })
        .collect()
}

/// Simple estimate of how favourable an ongoing conflict is for `actor`.
fn conflict_prior(state: &TnEGame, actor: Player) -> f32 {
    let c = if let Some(c) = state.internal_conflict.as_ref() {
        c
    } else if let Some(ext) = state.external_conflict.as_ref() {
        // Use the most relevant conflict for the actor, else the first.
        ext.conflicts
            .iter()
            .find(|c| c.attacker == actor || c.defender == actor)
            .or_else(|| ext.conflicts.first())
            .unwrap_or(&ext.conflicts[0])
    } else {
        return 0.0;
    };
    let (mine, theirs) = if c.attacker == actor {
        (c.attacker_base_strength, c.defender_base_strength)
    } else {
        (c.defender_base_strength, c.attacker_base_strength)
    };
    let swing = mine as f32 - theirs as f32;
    (2.0 + swing).max(0.0)
}

/// True if any opponent leader's kingdom touches `pos`.
fn any_opponent_kingdom_adjacent(state: &TnEGame, pos: Pos) -> Option<Player> {
    let connectable = state.board.connectable_bitboard();
    let neighbours = pos.neighbors();
    for i in 0..state.num_players as usize {
        let p = Player::from_index(i);
        if p == state.next_player() {
            continue;
        }
        let ops = state.players.get(p);
        for leader in [Leader::Red, Leader::Blue, Leader::Green, Leader::Black] {
            if let Some(lp) = ops.get_leader(leader) {
                let kmap = state.board.find_kingdom_map_fast(lp, connectable);
                if (neighbours & kmap).count_ones() > 0 {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn leader_score(ps: &crate::game::PlayerState, t: TileType) -> u8 {
    match t {
        TileType::Red => ps.score_red,
        TileType::Blue => ps.score_blue,
        TileType::Green => ps.score_green,
        TileType::Black => ps.score_black,
        TileType::Empty => 0,
    }
}

/// Normalise prior weights into a distribution with a probability floor
/// `epsilon` so the search can still discover moves the priors underestimate.
pub fn normalize_priors(weights: &[f32], epsilon: f32) -> Vec<f32> {
    let n = weights.len();
    if n == 0 {
        return vec![];
    }
    let total: f32 = weights.iter().sum();
    let mut out: Vec<f32> = if total > 0.0 {
        weights.iter().map(|w| w / total).collect()
    } else {
        vec![1.0 / n as f32; n]
    };
    let floor = epsilon / n as f32;
    // Blend: (1-eps) * p + floor.
    for p in out.iter_mut() {
        *p = (1.0 - epsilon) * *p + floor;
    }
    // Re-normalise to guard against float drift.
    let s: f32 = out.iter().sum();
    if s > 0.0 {
        for p in out.iter_mut() {
            *p /= s;
        }
    }
    out
}

/// Compatibility helper: build a `Tiles` from a single colour count.
pub fn tiles_of(t: TileType, n: u8) -> Tiles {
    match t {
        TileType::Red => Tiles { red: n, black: 0, green: 0, blue: 0 },
        TileType::Black => Tiles { red: 0, black: n, green: 0, blue: 0 },
        TileType::Green => Tiles { red: 0, black: 0, green: n, blue: 0 },
        TileType::Blue => Tiles { red: 0, black: 0, green: 0, blue: n },
        TileType::Empty => Tiles { red: 0, black: 0, green: 0, blue: 0 },
    }
}

/// Helper used by priors: convert a tile colour to its leader colour.
trait TileLeader {
    fn as_leader_via_type(&self) -> Leader;
}
impl TileLeader for TileType {
    fn as_leader_via_type(&self) -> Leader {
        match self {
            TileType::Red => Leader::Red,
            TileType::Blue => Leader::Blue,
            TileType::Green => Leader::Green,
            TileType::Black => Leader::Black,
            TileType::Empty => Leader::None,
        }
    }
}
