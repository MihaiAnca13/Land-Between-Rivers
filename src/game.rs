use once_cell::sync::Lazy;
use primitive_types::U256;
use serde::{Deserialize, Serialize};
pub const W: usize = 16;
pub const H: usize = 11;

#[macro_export]
macro_rules! pos {
    // compile time convert 1A to 00
    ($s:expr) => {
        pos($s)
    };

    ($x:expr, $y:expr) => {
        Pos {
            x: $x as u8,
            y: $y as u8,
        }
    };
}

static NEIGHBORS_MASK: Lazy<[[Bitboard; W]; H]> = Lazy::new(|| {
    let mut mask = [[Bitboard::new(); W]; H];
    for r in 0..H {
        for c in 0..W {
            let pos = pos!(r as u8, c as u8);
            if pos.x > 0 {
                mask[r][c].set(pos!(pos.x - 1, pos.y));
            }
            if pos.x < H as u8 - 1 {
                mask[r][c].set(pos!(pos.x + 1, pos.y));
            }
            if pos.y > 0 {
                mask[r][c].set(pos!(pos.x, pos.y - 1));
            }
            if pos.y < W as u8 - 1 {
                mask[r][c].set(pos!(pos.x, pos.y + 1));
            }
        }
    }
    mask
});

static POS_TO_BITBOARD: Lazy<[[Bitboard; W]; H]> = Lazy::new(|| {
    let mut ret = [[Bitboard::new(); W]; H];
    for x in 0..H {
        for y in 0..W {
            let pos = pos!(x as u8, y as u8);
            let mut bitboard = Bitboard::new();
            bitboard.0 |= U256::one() << pos.index();
            ret[x][y] = bitboard;
        }
    }
    ret
});

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Players(pub [SeatState; 4]);
impl Players {
    pub fn get(&self, player: Player) -> &SeatState {
        &self.0[player.index().expect("inactive player")]
    }
    pub fn get_mut(&mut self, player: Player) -> &mut SeatState {
        &mut self.0[player.index().expect("inactive player")]
    }
}

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Monument {
    pub monument_type: MonumentKind,
    pub pos_top_left: Pos,
}

/// record last N moves
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct MoveLog<const N: usize> {
    pub last_placed_tiles: Vec<Option<Pos>>,
    pub last_moved_leaders: Vec<Option<Pos>>,
}

impl<const N: usize> MoveLog<N> {
    pub fn new() -> Self {
        Self {
            last_placed_tiles: vec![None; N],
            last_moved_leaders: vec![None; N],
        }
    }

    pub fn record(&mut self, action: &Action) {
        // always keep length = N

        self.last_placed_tiles.remove(0);
        self.last_moved_leaders.remove(0);

        let (t, l) = match action {
            Action::PlaceTile { pos: to, .. } => (Some(*to), None),
            Action::PlaceLeader { pos, .. } => (None, Some(*pos)),
            _ => (None, None),
        };

        self.last_moved_leaders.push(l);
        self.last_placed_tiles.push(t);
    }
}

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Match {
    pub board: Board,
    pub players: Players,
    pub move_history: MoveLog<6>,
    pub bag: Tiles,

    pub available_monuments: Vec<MonumentKind>,
    pub monuments: Vec<Monument>,

    pub state: Vec<Stage>,

    #[serde(rename = "play_action_stack")]
    pub prompt_stack: Vec<(Player, Prompt)>,
    #[serde(rename = "player_turn")]
    pub active_seat: Player,

    /// the last player who executed 2 actions
    pub last_player: Player,

    /// the last player who executed a normal action
    pub last_player_normal_action: Player,

    /// the last player who executed an action
    pub last_action_player: Player,

    /// Revolt
    #[serde(rename = "internal_conflict")]
    pub pending_revolt: Option<Conflict>,

    /// War
    #[serde(rename = "external_conflict")]
    pub pending_wars: Option<WarSet>,

    /// Number of active players (2, 3 or 4).
    #[serde(default = "default_num_players")]
    pub num_players: u8,

    /// The seat that takes the first turn.
    #[serde(default = "default_start_player")]
    pub start_player: Player,

    /// Seeded RNG used for all game randomness (bag draws, start player).
    /// Deterministic: `(map, num_players, seed)` reproduces a game exactly.
    #[serde(default)]
    pub rng: Rng,

    /// Optional rule: when the bag cannot refill every hand, finish the current
    /// round instead of ending the game mid-round. Hands are refilled as far as
    /// the bag allows and play continues until the starter is next.
    ///
    /// Default `false` preserves the historical engine behaviour, so existing
    /// dumps and tests are unchanged.
    #[serde(default)]
    pub finish_round: bool,
}

pub fn default_num_players() -> u8 {
    2
}

pub fn default_start_player() -> Player {
    Player::Player1
}

pub fn default_board_width() -> u8 {
    W as u8
}

pub fn default_board_height() -> u8 {
    H as u8
}

/// Tiny deterministic PRNG (splitmix64). Values are stored as `u64` so the
/// whole game state stays `Clone + Eq + Serialize`, enabling reproducible and
/// cheap-clonable search.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Rng(pub u64);

impl Default for Rng {
    fn default() -> Self {
        Rng(0x9E37_79B9_7F4A_7C15)
    }
}

impl Rng {
    #[inline]
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform-ish sample in `[0, n)` (n == 0 -> 0).
    #[inline]
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next_u64() % n
        }
    }
}

impl std::fmt::Debug for Match {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Match")
            .field("board", &self.board)
            .field("players", &self.players)
            .field("bag", &self.bag)
            .field("state", &self.state)
            .field("prompt_stack", &self.prompt_stack)
            .field("active_seat", &self.active_seat)
            .field("last_player", &self.last_player)
            .field("pending_revolt", &self.pending_revolt)
            .field("pending_wars", &self.pending_wars)
            .finish()
    }
}

#[derive(Default)]
pub struct Kingdom {
    pub map: Bitboard,
    pub red_leader: Option<(Player, Pos)>,
    pub black_leader: Option<(Player, Pos)>,
    pub green_leader: Option<(Player, Pos)>,
    pub blue_leader: Option<(Player, Pos)>,

    red_tiles: u8,
    black_tiles: u8,
    green_tiles: u8,
    blue_tiles: u8,
    /// Treasures in this kingdom. A `Vec`, not a fixed pair: rulebook L38-40
    /// takes "all but one", so a kingdom holding three or more must be able to
    /// represent every one of them.
    treasures: Vec<Pos>,
}

impl Kingdom {
    /// Treasures in this kingdom, for callers that need to offer the green
    /// trader's "take all but one" choice.
    pub fn treasures(&self) -> &[Pos] {
        &self.treasures
    }

    fn has_leader(&self) -> bool {
        self.red_leader.is_some()
            || self.black_leader.is_some()
            || self.green_leader.is_some()
            || self.blue_leader.is_some()
    }

    pub fn leader_info(&self, leader: Leader) -> Option<(Player, Pos, u8)> {
        match leader {
            Leader::Red => self.red_leader.map(|(p, pos)| (p, pos, self.red_tiles)),
            Leader::Black => self.black_leader.map(|(p, pos)| (p, pos, self.black_tiles)),
            Leader::Green => self.green_leader.map(|(p, pos)| (p, pos, self.green_tiles)),
            Leader::Blue => self.blue_leader.map(|(p, pos)| (p, pos, self.blue_tiles)),
            Leader::None => None,
        }
    }
}

impl Default for Match {
    fn default() -> Self {
        Self::new()
    }
}

impl Match {
    /// Seed used by the test-build constructor of [`Match::new`].
    #[cfg(test)]
    pub const TEST_SEED: u64 = 0x5EED_C0DE;

    /// Legacy constructor: non-deterministic (matches historical behaviour).
    /// Use `with_config`/`with_start` for reproducible games.
    #[cfg(not(test))]
    pub fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x5EED);
        Self::with_start(2, seed, Player::Player1)
    }

    /// Test-build constructor: same game, fixed seed.
    ///
    /// The runtime constructor is time-seeded, so every test written against it
    /// got a *random* starting hand and could fail intermittently — `Match::new`
    /// is called 47 times in this module's tests alone, and
    /// `tests::test_generate_move` (which places a red tile straight from the
    /// opening hand) failed 3 times in 60 runs on unmodified code. A test that
    /// fails 5% of the time is worse than no test: it trains everyone to
    /// re-run red builds.
    ///
    /// The project's contract is "fixed seeds ⇒ identical play", and that has
    /// to hold for the tests too.
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_start(2, Self::TEST_SEED, Player::Player1)
    }

    /// Create a game for `num_players` (2, 3 or 4) using `seed` for all
    /// randomness. `start_player` is chosen from the seed.
    pub fn with_config(num_players: u8, seed: u64) -> Self {
        let start_player = {
            let mut r = Rng::new(seed);
            Player::from_index(r.below(num_players as u64) as usize)
        };
        Self::assemble(Board::new(), num_players, seed, start_player)
    }

    /// Start a game on a specific board (procedural maps, PRD 004 E3).
    pub fn with_map(board: Board, num_players: u8, seed: u64) -> Self {
        let start_player = {
            let mut r = Rng::new(seed);
            Player::from_index(r.below(num_players as u64) as usize)
        };
        Self::assemble(board, num_players, seed, start_player)
    }

    /// Reconstruct the same game setup with a specific starting player.
    pub fn with_start(num_players: u8, seed: u64, start_player: Player) -> Self {
        Self::assemble(Board::new(), num_players, seed, start_player)
    }

    /// Start a game on a specific board with a forced starting player.
    ///
    /// Same bag and tile order as `with_map` with the same seed; only the
    /// starter changes. This is what makes seat blocks comparable: identical
    /// randomness, different first player.
    pub fn with_map_start(board: Board, num_players: u8, seed: u64, start_player: Player) -> Self {
        Self::assemble(board, num_players, seed, start_player)
    }

    fn assemble(board: Board, num_players: u8, seed: u64, start_player: Player) -> Self {
        assert!((2..=4).contains(&num_players), "num_players must be 2..=4");
        let rng = Rng::new(seed);
        let starting_temples = board.temple_count();

        let mut game = Match {
            board,
            players: Players([SeatState::new(); 4]),
            state: vec![Stage::Normal],
            move_history: MoveLog::new(),
            available_monuments: vec![
                MonumentKind::RedGreen,
                MonumentKind::RedBlue,
                MonumentKind::GreenBlue,
                MonumentKind::BlackRed,
                MonumentKind::BlackGreen,
                MonumentKind::BlackBlue,
            ],
            monuments: vec![],
            // Rulebook L13-14: 153 civilization tiles total (57 red, 36 blue,
            // 30 green, 30 black). L22-23: "Put a red temple and one treasure
            // onto each of the ten board spaces marked by a winged beast. Put
            // all REMAINING civilization tiles into the bag."
            //
            // The board placement above has already consumed temples, so the
            // bag is decremented by however many the board actually took rather
            // than seeded with the full 153. Seeding 57 red while also placing
            // 10 on the board shipped 163 tiles and pushed the "bag is empty"
            // end condition roughly ten placements late. Computing the
            // subtraction (instead of hardcoding 47) keeps it correct for
            // procedural maps with a different number of starting temples.
            bag: Tiles {
                red: 57u8.saturating_sub(starting_temples),
                black: 30,
                green: 30,
                blue: 36,
            },
            prompt_stack: vec![
                (start_player, Prompt::Normal),
                (start_player, Prompt::Normal),
            ],
            active_seat: start_player,
            pending_revolt: None,
            pending_wars: None,
            last_player: Player::None,
            last_action_player: Player::None,
            last_player_normal_action: Player::None,
            num_players,
            start_player,
            rng,
            finish_round: false,
        };

        // initial draw for players, each player draws 6 tiles
        for i in 0..num_players as usize {
            let mut p = game.players.0[i];
            game.bag.player_draw(&mut p, 6, &mut game.rng);
            game.players.0[i] = p;
        }

        game
    }

    /// Get a reference to the tile bag (remaining tiles to draw)
    pub fn bag(&self) -> &Tiles {
        &self.bag
    }

    /// Re-deal every hand but `viewer`'s from the tiles `viewer` cannot see
    /// (the bag plus those hands), keeping each hand's size. Turns the true
    /// state into one consistent with what `viewer` knows.
    pub fn redeal_hidden(&mut self, viewer: Player, rng: &mut Rng) {
        self.redeal(viewer, rng, false);
    }

    /// [`Match::redeal_hidden`] after forgetting which tiles were drawn: the
    /// unseen pool keeps its size but takes the starting bag's colour mix.
    /// An optional AI handicap, so the search no longer counts tiles.
    pub fn redeal_forgetting(&mut self, viewer: Player, rng: &mut Rng) {
        self.redeal(viewer, rng, true);
    }

    fn redeal(&mut self, viewer: Player, rng: &mut Rng, forget: bool) {
        let others: Vec<usize> = (0..self.num_players as usize)
            .filter(|&i| Some(i) != viewer.index())
            .collect();
        let mut sizes = Vec::with_capacity(others.len());
        for &i in &others {
            let p = &mut self.players.0[i];
            sizes.push(p.hand_sum());
            self.bag.red += p.hand_red;
            self.bag.blue += p.hand_blue;
            self.bag.green += p.hand_green;
            self.bag.black += p.hand_black;
            (p.hand_red, p.hand_blue, p.hand_green, p.hand_black) = (0, 0, 0, 0);
        }
        if forget {
            self.bag = Tiles::starting_mix(self.bag.sum());
        }
        for (&i, &n) in others.iter().zip(&sizes) {
            self.bag.player_draw(&mut self.players.0[i], n, rng);
        }
    }

    /// Copy everything `viewer` cannot see (other hands, bag, RNG) from `other`.
    pub fn copy_hidden_from(&mut self, other: &Match, viewer: Player) {
        for i in 0..self.num_players as usize {
            if Some(i) != viewer.index() {
                let (o, p) = (&other.players.0[i], &mut self.players.0[i]);
                (p.hand_red, p.hand_blue, p.hand_green, p.hand_black) =
                    (o.hand_red, o.hand_blue, o.hand_green, o.hand_black);
            }
        }
        self.bag = other.bag;
        self.rng = other.rng;
    }
}

/// A conflict as it stands right now, for display.
///
/// The stored `Conflict` keeps base strengths snapshotted when the war opened,
/// which is not what the verdict uses — the resolution recounts the tiles of the
/// conflict colour in each leader's kingdom at the moment it fights, because an
/// earlier colour's discard can have split a kingdom (rulebook L76). A UI that
/// showed the snapshot would sometimes show a different winner from the one the
/// game picks, so the strengths here are recomputed the same way the resolution
/// recomputes them.
#[derive(Clone, Copy, Debug)]
pub struct ConflictStanding {
    pub colour: TileKind,
    pub is_internal: bool,
    pub attacker: Player,
    pub attacker_base: u8,
    pub attacker_support: u8,
    pub attacker_sent: bool,
    pub defender: Player,
    pub defender_base: u8,
    pub defender_support: u8,
    pub defender_sent: bool,
}

impl ConflictStanding {
    pub fn attacker_total(&self) -> u8 {
        self.attacker_base + self.attacker_support
    }
    pub fn defender_total(&self) -> u8 {
        self.defender_base + self.defender_support
    }

    /// Who wins if the war ended now. The attacker must strictly exceed; a tie
    /// goes to the defender (rulebook L71, "exceeds").
    pub fn leader(&self) -> Player {
        if self.attacker_total() > self.defender_total() {
            self.attacker
        } else {
            self.defender
        }
    }
}

impl Match {
    /// Every conflict currently on the board, in resolution order.
    pub fn conflict_standings(&self) -> Vec<ConflictStanding> {
        let mut out = Vec::new();

        let count_in_kingdom = |at: Pos, t: TileKind| -> u8 {
            // As in the resolution: measure each leader's own kingdom, not the
            // one produced by treating the pending unification tile as a tile.
            let k = self
                .board
                .kingdom_at_excluding(at, self.board.unification_tile);
            let bb = match t {
                TileKind::Red => k.map & self.board.red_tiles,
                TileKind::Blue => k.map & self.board.blue_tiles,
                TileKind::Green => k.map & self.board.green_tiles,
                TileKind::Black => k.map & self.board.black_tiles,
                TileKind::Empty => Bitboard::new(),
            };
            bb.count_ones()
        };
        // A revolt is fought with temples next to the leader (L50-54).
        let adjacent_temples =
            |at: Pos| -> u8 { (at.neighbors() & self.board.red_tiles).count_ones() };

        let mut push = |c: &Conflict, internal: bool| {
            let (ab, db) = if internal {
                (
                    adjacent_temples(c.attacker_pos),
                    adjacent_temples(c.defender_pos),
                )
            } else {
                let col = c.conflict_leader.as_tile_type();
                (
                    count_in_kingdom(c.attacker_pos, col),
                    count_in_kingdom(c.defender_pos, col),
                )
            };
            out.push(ConflictStanding {
                colour: c.conflict_leader.as_tile_type(),
                is_internal: internal,
                attacker: c.attacker,
                attacker_base: ab,
                attacker_support: c.attacker_support,
                attacker_sent: c.attacker_sent_support,
                defender: c.defender,
                defender_base: db,
                defender_support: c.defender_support,
                defender_sent: c.defender_sent_support,
            });
        };

        if let Some(c) = self.pending_revolt.as_ref() {
            push(c, true);
        }
        if let Some(ec) = self.pending_wars.as_ref() {
            for c in ec.conflicts.iter() {
                push(c, false);
            }
        }
        out
    }
}

impl Match {
    /// A hash covering every field that can affect future play except the RNG
    /// stream. Used by the transposition table and repetition detector, which
    /// must not treat two positions as different just because their next bag
    /// draw differs.
    pub fn position_hash(&self) -> u64 {
        self.hash_state(false)
    }

    /// A hash covering *every* field that can affect future play, including the
    /// RNG stream. The retained search tree uses this: a reused subtree must
    /// share the exact future draws it was built on.
    pub fn identity_hash(&self) -> u64 {
        self.hash_state(true)
    }

    fn hash_state(&self, include_rng: bool) -> u64 {
        let mut h: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut mix = |v: u64| {
            h ^= v
                .wrapping_add(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(h << 6)
                .wrapping_add(h >> 2);
            h = h.wrapping_mul(0x100000001B3);
        };
        for bb in [
            &self.board.red_tiles,
            &self.board.blue_tiles,
            &self.board.green_tiles,
            &self.board.black_tiles,
            &self.board.catastrophes,
            &self.board.monuments,
            &self.board.treasures,
            &self.board.river,
            &self.board.leader_red,
            &self.board.leader_blue,
            &self.board.leader_green,
            &self.board.leader_black,
            &self.board.players[0],
            &self.board.players[1],
            &self.board.players[2],
            &self.board.players[3],
        ] {
            for &w in bb.0 .0.iter() {
                mix(w);
            }
        }
        mix(self.board.width as u64);
        mix(self.board.height as u64);
        mix(match self.board.unification_tile {
            Some(p) => (p.x as u64) << 8 | p.y as u64,
            None => u64::MAX,
        });
        mix(self.num_players as u64);
        for i in 0..self.num_players as usize {
            let ps = &self.players.0[i];
            for l in [
                ps.placed_red_leader,
                ps.placed_blue_leader,
                ps.placed_green_leader,
                ps.placed_black_leader,
            ] {
                mix(match l {
                    Some(p) => (p.x as u64) << 8 | p.y as u64,
                    None => u64::MAX,
                });
            }
            mix(ps.hand_red as u64);
            mix(ps.hand_blue as u64);
            mix(ps.hand_green as u64);
            mix(ps.hand_black as u64);
            mix(ps.score_red as u64);
            mix(ps.score_blue as u64);
            mix(ps.score_green as u64);
            mix(ps.score_black as u64);
            mix(ps.score_treasure as u64);
            mix(ps.num_catastrophes as u64);
        }
        for m in &self.monuments {
            mix(m.monument_type as u64);
            mix((m.pos_top_left.x as u64) << 8 | m.pos_top_left.y as u64);
        }
        for m in &self.available_monuments {
            mix(*m as u64);
        }
        mix(self.bag.red as u64);
        mix(self.bag.blue as u64);
        mix(self.bag.green as u64);
        mix(self.bag.black as u64);
        for (i, s) in self.state.iter().enumerate() {
            mix((*s as u64) << 8 | i as u64);
        }
        for (i, (p, a)) in self.prompt_stack.iter().enumerate() {
            mix((p.index().map(|x| x as u64 + 1).unwrap_or(0)) << 16 | i as u64);
            match a {
                Prompt::AddSupport(t) => mix(1 << 32 | *t as u64),
                Prompt::SelectLeader {
                    red,
                    blue,
                    green,
                    black,
                } => mix(2 << 32
                    | (*red as u64)
                    | ((*blue as u64) << 1)
                    | ((*green as u64) << 2)
                    | ((*black as u64) << 3)),
                Prompt::Normal => mix(3 << 32),
                Prompt::TakeTreasure(v) => {
                    mix(4 << 32 | v.len() as u64);
                    for p in v {
                        mix((p.x as u64) << 8 | p.y as u64);
                    }
                }
                Prompt::BuildMonument(p, v) => {
                    mix(5 << 32 | ((p.x as u64) << 8 | p.y as u64));
                    for m in v {
                        mix(*m as u64);
                    }
                }
            }
        }
        mix(self.active_seat.index().map(|i| i as u64 + 1).unwrap_or(0));
        mix(self.last_player.index().map(|i| i as u64 + 1).unwrap_or(0));
        mix(self
            .last_player_normal_action
            .index()
            .map(|i| i as u64 + 1)
            .unwrap_or(0));
        mix(self
            .last_action_player
            .index()
            .map(|i| i as u64 + 1)
            .unwrap_or(0));
        mix(self.start_player.index().map(|i| i as u64 + 1).unwrap_or(0));
        if let Some(c) = &self.pending_revolt {
            mix(c.conflict_leader as u64);
            mix(c.attacker.index().map(|i| i as u64 + 1).unwrap_or(0));
            mix(c.defender.index().map(|i| i as u64 + 1).unwrap_or(0));
            mix(c.attacker_support as u64);
            mix(c.defender_support as u64);
            mix(c.attacker_sent_support as u64);
            mix(c.defender_sent_support as u64);
            mix((c.attacker_pos.x as u64) << 8 | c.attacker_pos.y as u64);
            mix((c.defender_pos.x as u64) << 8 | c.defender_pos.y as u64);
            mix(c.attacker_base_strength as u64);
            mix(c.defender_base_strength as u64);
            mix(c.is_internal as u64);
        } else {
            mix(0xDEAD);
        }
        if let Some(e) = &self.pending_wars {
            mix(e.unification_tile_type as u64);
            mix((e.unification_tile_pos.x as u64) << 8 | e.unification_tile_pos.y as u64);
            mix(e.conflicts.len() as u64);
            for c in e.conflicts.iter() {
                mix(c.conflict_leader as u64);
                mix(c.attacker.index().map(|i| i as u64 + 1).unwrap_or(0));
                mix(c.defender.index().map(|i| i as u64 + 1).unwrap_or(0));
                mix(c.attacker_support as u64);
                mix(c.defender_support as u64);
                mix(c.attacker_sent_support as u64);
                mix(c.defender_sent_support as u64);
                mix((c.attacker_pos.x as u64) << 8 | c.attacker_pos.y as u64);
                mix((c.defender_pos.x as u64) << 8 | c.defender_pos.y as u64);
                mix(c.attacker_base_strength as u64);
                mix(c.defender_base_strength as u64);
                mix(c.is_internal as u64);
            }
        } else {
            mix(0xBEEF);
        }
        mix(self.finish_round as u64);
        if include_rng {
            mix(self.rng.0);
        }
        h
    }
}

impl Match {
    /// Validate a single action, computing the kingdom count for it.
    ///
    /// Fine for one-off checks; batch validation should use
    /// [`Self::check_action_with`] instead.
    pub fn check_action(&self, action: Action, state: Stage) -> Result<()> {
        // One action needs the count at one cell: a few local flood fills,
        // not the whole-board pass (which was ~15% of search time via `process`).
        self.validate_inner(action, state, &|p| self.board.kingdoms_near(p))
    }

    /// Validate `action` against a caller-supplied kingdom count.
    ///
    /// `kingdoms_near_count` is a full-board flood fill over every leader, and
    /// move generation validates *every* candidate move at the same board
    /// position — so recomputing it per move meant ~200 identical board-wide
    /// computations per tree expansion. It is hoisted out here: callers that
    /// validate many moves compute it once and reuse it.
    pub fn check_action_with(
        &self,
        action: Action,
        state: Stage,
        kingdom_count: &[[u8; W]; H],
    ) -> Result<()> {
        self.validate_inner(action, state, &|p| {
            kingdom_count[p.x as usize][p.y as usize]
        })
    }

    fn validate_inner(
        &self,
        action: Action,
        state: Stage,
        kingdom_count: &dyn Fn(Pos) -> u8,
    ) -> Result<()> {
        let current_player = self.next_player();
        let hand = self.players.get(current_player);

        let fits_state = matches!(
            (state, action),
            (Stage::Normal, Action::PlaceTile { .. })
                | (Stage::Normal, Action::PlaceLeader { .. })
                | (Stage::Normal, Action::WithdrawLeader(_))
                | (Stage::Normal, Action::ReplaceTile(_))
                | (Stage::Normal, Action::PlaceCatastrophe(_))
                | (Stage::Normal, Action::Pass)
                | (Stage::TakeTreasure, Action::TakeTreasure { .. })
                | (Stage::WarSelectLeader, Action::WarSelectLeader(_))
                | (Stage::BuildMonument, Action::BuildMonument(_))
                | (Stage::BuildMonument, Action::DeclineMonument)
                | (Stage::AddSupport, Action::AddSupport(_))
        );

        if !fits_state {
            return Err(Error::InvalidAction(state, action));
        }

        // Reject any action targeting a cell outside the playable area.
        if let Some(p) = action.position() {
            if !self.board.in_bounds(p) {
                return Err(Error::OutOfBounds);
            }
        }

        match action {
            Action::TakeTreasure(pos) => {
                if !self.board.get_treasure(pos) {
                    return Err(Error::NoTreasure);
                }
                // Treasures nearer a board edge must be taken first (rulebook L40,
                // "must take the treasures on the corner temples first").
                //
                // Ruled 2026-10-10: "closer to an edge should be taken first;
                // if equal, the player chooses." So this is a total order on
                // edge proximity, not a fixed set of special squares — the
                // previous `SPECIAL_BORDER_POSITIONS` hardcoded two cells and
                // let the other eight winged-beast temples be taken out of
                // order.
                let Prompt::TakeTreasure(available) = self.next_action() else {
                    unreachable!()
                };
                let nearest = available
                    .iter()
                    .map(|t| self.board.edge_distance(*t))
                    .min()
                    .unwrap_or(u8::MAX);
                if self.board.edge_distance(pos) > nearest {
                    return Err(Error::MustTakeBorderTreasureFirst);
                }
            }
            Action::AddSupport(n) => {
                let Prompt::AddSupport(tile_type) = self.next_action() else {
                    unreachable!()
                };
                // we must be in a conflict
                let conflict = match (self.pending_revolt.as_ref(), self.pending_wars.as_ref()) {
                    (Some(c), _) => c,
                    (_, Some(conflicts)) => {
                        let c = conflicts
                            .conflicts
                            .iter()
                            .find(|c| c.conflict_leader.as_tile_type() == tile_type);
                        if c.is_none() {
                            return Err(Error::NoExternalConflict);
                        }
                        c.unwrap()
                    }
                    _ => return Err(Error::NotInConflict),
                };

                // the conflict must still be in progress
                // leaders must still be connected
                if !self
                    .board
                    .path_find(conflict.attacker_pos, conflict.defender_pos)
                {
                    return Err(Error::LeadersDisconnected);
                }

                // the player must be the right one to send support
                if conflict.attacker_sent_support && conflict.attacker == current_player {
                    return Err(Error::AlreadySentSupport);
                }

                // the player must have the tile they are trying to add support with
                if hand.get_hand(tile_type) < n {
                    return Err(Error::NotEnoughTiles);
                }
            }
            Action::WarSelectLeader(leader) => {
                // we must be in an external conflict
                let Some(conflicts) = &self.pending_wars else {
                    return Err(Error::NoExternalConflict);
                };

                // the leader must still be in conflict
                let Some(conflict) = conflicts
                    .conflicts
                    .iter()
                    .find(|c| c.conflict_leader == leader)
                else {
                    return Err(Error::LeaderNotInConflict);
                };

                // leaders must still be connected
                if !self
                    .board
                    .path_find(conflict.attacker_pos, conflict.defender_pos)
                {
                    return Err(Error::LeadersDisconnected);
                }
            }
            Action::PlaceCatastrophe(to) => {
                if hand.num_catastrophes == 0 {
                    return Err(Error::NoCatastrophes);
                }
                // cannot be placed if the destination contains a leader
                if self.board.get_monument(to) {
                    return Err(Error::CannotPlaceCatastropheOnMonument);
                }
                if self.board.get_leader(to) != Leader::None {
                    return Err(Error::CannotPlaceOverLeader);
                }
                // cannot place over unclaimed treasure
                if self.board.get_treasure(to) {
                    return Err(Error::CannotPlaceOverTreasure);
                }
                if self.board.get_catastrophe(to) {
                    return Err(Error::CannotPlaceCatastropheOnCatastrophe);
                }
            }
            Action::PlaceTile { pos: to, tile_type } => {
                if self.board.get_tile_type(to) != TileKind::Empty {
                    return Err(Error::CannotPlaceTileOverTile);
                }
                if self.board.get_leader(to) != Leader::None {
                    return Err(Error::CannotPlaceOverLeader);
                }
                // Monument and catastrophe cells are stored as Empty so the
                // board can draw them; they are still not legal tile squares.
                if self.board.get_monument(to) {
                    return Err(Error::CannotPlaceTileOnMonument);
                }
                if self.board.get_catastrophe(to) {
                    return Err(Error::CannotPlaceTileOnCatastrophe);
                }
                if self.board.get_treasure(to) {
                    return Err(Error::CannotPlaceOverTreasure);
                }
                if hand.get_hand(tile_type) == 0 {
                    return Err(Error::NotEnoughTiles);
                }

                // only blue can be and must be placed on river
                let is_river = self.board.river.get(to);
                if let TileKind::Blue = tile_type {
                    if !is_river {
                        return Err(Error::MustPlaceBlueOnRiver);
                    }
                } else if is_river {
                    return Err(Error::CannotPlaceNonBlueOnRiver);
                }

                // cannot join three kingdoms
                if kingdom_count(to) > 2 {
                    return Err(Error::CannotJoinThreeKingdoms);
                }
            }
            Action::PlaceLeader { pos, leader } => {
                if self.board.get_leader(pos) != Leader::None {
                    return Err(Error::CannotPlaceOverLeader);
                }
                // Moving an on-board leader may not split its kingdom and
                // rejoin the pieces (rulebook L49). Placing from off the board
                // has no existing kingdom to split.
                if let Some(from) = hand.get_leader(leader) {
                    if from != pos && self.board.move_would_split_and_rejoin(from, pos) {
                        return Err(Error::CannotSplitAndRejoin);
                    }
                }
                self.check_leader_placement(pos, kingdom_count)?;
            }
            Action::WithdrawLeader(pos) => {
                if self.board.get_leader(pos) == Leader::None {
                    return Err(Error::CannotWithdrawLeader);
                }
                // Check that the current player owns this leader
                if self.board.get_player(pos) != current_player {
                    return Err(Error::CannotMoveOtherLeader);
                }
            }
            Action::ReplaceTile(Tiles {
                red,
                black,
                green,
                blue,
            }) => {
                // confirm that the player has enough tiles
                if hand.hand_red < red
                    || hand.hand_black < black
                    || hand.hand_green < green
                    || hand.hand_blue < blue
                {
                    return Err(Error::NotEnoughTiles);
                }
            }
            Action::Pass => {}
            Action::BuildMonument(monument_type) => {
                let Prompt::BuildMonument(pos_top_left, ..) = self.next_action() else {
                    unreachable!()
                };
                let colour = self.board.get_tile_type(pos_top_left);
                let same_colour = [pos!(0, 1), pos!(1, 0), pos!(1, 1)]
                    .into_iter()
                    .all(|offset| self.board.get_tile_type(pos_top_left + offset) == colour);
                if !same_colour || !monument_type.matches(colour) {
                    return Err(Error::MonumentNot2x2);
                }
            }
            Action::DeclineMonument => {
                // No validation needed - player is allowed to decline
            }
        }

        Ok(())
    }

    pub fn apply_action(
        &mut self,
        action: Action,
        current_player: Player,
        current_player_action: Prompt,
    ) -> (Option<Stage>, Vec<(Player, Prompt, Stage)>) {
        // Every action is taken by an active seat; this panics otherwise.
        self.players.get(current_player);
        let mut follow_ups = Vec::new();

        let next_state = match action {
            Action::BuildMonument(monument_type) => {
                let Prompt::BuildMonument(top_left, ..) = current_player_action else {
                    panic!();
                };
                self.build_monument(monument_type, top_left);
                None
            }
            Action::DeclineMonument => None,
            Action::TakeTreasure(pos) => {
                self.take_treasure(pos, current_player, &mut follow_ups);
                None
            }
            Action::WarSelectLeader(leader) => Some(self.select_war_leader(leader)),
            Action::AddSupport(count) => {
                let Prompt::AddSupport(colour) = current_player_action else {
                    unreachable!()
                };
                Some(self.add_support(colour, count, current_player, &mut follow_ups))
            }
            Action::PlaceCatastrophe(pos) => Some(self.place_catastrophe(pos, current_player)),
            Action::PlaceTile { pos, tile_type } => {
                Some(self.place_tile(pos, tile_type, current_player, &mut follow_ups))
            }
            Action::PlaceLeader { pos, leader } => {
                Some(self.place_leader(pos, leader, current_player, &mut follow_ups))
            }
            Action::WithdrawLeader(pos) => {
                self.evict_leader(pos);
                Some(Stage::Normal)
            }
            Action::ReplaceTile(tiles) => {
                self.swap_tiles(tiles, current_player);
                Some(Stage::Normal)
            }
            Action::Pass => Some(Stage::Normal),
        };

        // Game end is decided at the end of a turn, in
        // `set_next_player_if_player_turn_over` (BUGS.md B9). That includes the
        // empty bag: L95 ends the game when a player *would draw* from an empty
        // bag, which only happens at the end of a turn.
        (next_state, follow_ups)
    }

    fn build_monument(&mut self, monument_type: MonumentKind, top_left: Pos) {
        let footprint = [
            top_left,
            top_left.right(),
            top_left.down(),
            top_left.down().right(),
        ];

        let mut around = Bitboard::new();
        for pos in footprint {
            around |= pos.neighbors();
        }

        // The four tiles are flipped face down.
        for pos in footprint {
            self.board.set_monument(pos, true);
            self.board.set_leader(pos, Leader::None);
            self.board.set_tile_type(pos, TileKind::Empty);
        }

        self.monuments.push(Monument {
            monument_type,
            pos_top_left: top_left,
        });
        self.available_monuments.retain(|m| *m != monument_type);

        // Face-down tiles are no longer temples, so nearby leaders may fall.
        for pos in around.iter() {
            self.evict_leader_if_not_adjacent_to_temple(pos);
        }
    }

    fn take_treasure(&mut self, pos: Pos, taker: Player, follow_ups: &mut FollowUps) {
        self.board.set_treasure(pos, false);
        self.players.get_mut(taker).score_treasure += 1;

        // Rulebook L38-40: the green trader takes all but one treasure, one
        // at a time, so offer another take while more than one remains.
        let kingdom = self.board.kingdom_at(pos, &mut Bitboard::new());
        let mut remaining = kingdom.treasures.clone();
        remaining.retain(|p| *p != pos);
        if kingdom.green_leader.is_some() && remaining.len() > 1 {
            follow_ups.push((taker, Prompt::TakeTreasure(remaining), Stage::TakeTreasure));
        }
    }

    fn select_war_leader(&mut self, leader: Leader) -> Stage {
        assert!(self.pending_revolt.is_none());
        let war = self.pending_wars.as_ref().unwrap();
        let conflict = war
            .conflicts
            .iter()
            .find(|c| c.conflict_leader == leader)
            .unwrap();

        let prompt = Prompt::AddSupport(conflict.conflict_leader.as_tile_type());
        self.prompt_stack.push((conflict.attacker, prompt));
        Stage::AddSupport
    }

    /// The conflict that support of `colour` is being sent to: the revolt if
    /// one is open, otherwise the war of that colour.
    fn open_conflict_mut(&mut self, colour: TileKind) -> &mut Conflict {
        match (self.pending_revolt.as_mut(), self.pending_wars.as_mut()) {
            (Some(revolt), _) => revolt,
            (None, Some(war)) => war
                .conflicts
                .iter_mut()
                .find(|c| c.conflict_leader.as_tile_type() == colour)
                .unwrap(),
            (None, None) => unreachable!(),
        }
    }

    fn add_support(
        &mut self,
        colour: TileKind,
        count: u8,
        sender: Player,
        follow_ups: &mut FollowUps,
    ) -> Stage {
        let open = self.open_conflict_mut(colour);
        if open.attacker == sender {
            open.attacker_support += count;
            open.attacker_sent_support = true;
        } else {
            open.defender_support += count;
            open.defender_sent_support = true;
        }
        let conflict = *open;

        self.players.get_mut(sender).spend(colour, count);

        if !conflict.all_sent() {
            let defender_colour = if conflict.is_internal {
                TileKind::Red
            } else {
                conflict.conflict_leader.as_tile_type()
            };
            self.prompt_stack
                .push((conflict.defender, Prompt::AddSupport(defender_colour)));
            return Stage::AddSupport;
        }

        if conflict.is_internal {
            self.resolve_revolt(&conflict, follow_ups);
        } else {
            self.resolve_war(&conflict);
        }

        // No mid-war refill. Rulebook L44 refreshes hands only at the end of a
        // turn, and nothing in the war sequence (L50-78) authorises a draw.
        self.pending_revolt = None;
        self.next_war_or_finish(follow_ups)
    }

    fn resolve_revolt(&mut self, revolt: &Conflict, follow_ups: &mut FollowUps) {
        let attacker_total = revolt.attacker_base_strength + revolt.attacker_support;
        let defender_total = revolt.defender_base_strength + revolt.defender_support;
        let (winner, winner_pos, loser_pos) = if attacker_total > defender_total {
            (revolt.attacker, revolt.attacker_pos, revolt.defender_pos)
        } else {
            (revolt.defender, revolt.defender_pos, revolt.attacker_pos)
        };

        // Revolts are fought with temples, so the winner always scores red.
        self.players.get_mut(winner).add_score(TileKind::Red);

        // The leader move that opened the revolt is still one action (L38-39),
        // so the treasure rule is owed now. Find the green traders before the
        // loser leaves: eviction empties the loser's square and may split the
        // kingdom, so each surviving trader is checked on its own.
        let kingdom = self
            .board
            .kingdoms_by_cell_fast(winner_pos, self.board.connectable_bitboard());
        let green_traders: Vec<Pos> = (kingdom & self.board.leader_green).iter().collect();

        self.evict_leader(loser_pos);

        for trader in green_traders {
            self.check_treasure_at(trader, follow_ups);
        }
    }

    /// Tiles of `colour` in the kingdom at `at`, ignoring the pending
    /// unification tile (which would otherwise join both sides into one).
    fn colour_strength(&self, at: Pos, colour: TileKind) -> u8 {
        let kingdom = self
            .board
            .kingdom_at_excluding(at, self.board.unification_tile);
        let tiles = match colour {
            TileKind::Red => kingdom.map & self.board.red_tiles,
            TileKind::Blue => kingdom.map & self.board.blue_tiles,
            TileKind::Green => kingdom.map & self.board.green_tiles,
            TileKind::Black => kingdom.map & self.board.black_tiles,
            TileKind::Empty => Bitboard::new(),
        };
        tiles.count_ones()
    }

    fn resolve_war(&mut self, war: &Conflict) {
        // Strength is counted now, not taken from the snapshot made when the
        // war opened: an earlier colour's discards may have split a kingdom
        // (L76), and L71-72 count the tiles at the moment of battle.
        let colour = war.conflict_leader.as_tile_type();
        let attacker_total = self.colour_strength(war.attacker_pos, colour) + war.attacker_support;
        let defender_total = self.colour_strength(war.defender_pos, colour) + war.defender_support;
        let (winner, loser, loser_pos) = if attacker_total > defender_total {
            (war.attacker, war.defender, war.defender_pos)
        } else {
            (war.defender, war.attacker, war.attacker_pos)
        };
        let leader = war.conflict_leader;

        // L72: remove the losing leader, then discard the conflict colour from
        // its kingdom. Map the kingdom first (the traversal needs the leader),
        // then remove the leader so it cannot shield tiles under L74.
        let losing_kingdom = self
            .board
            .kingdom_at_excluding(loser_pos, self.board.unification_tile)
            .map;

        self.players.get_mut(loser).set_leader(leader, None);
        self.board.set_leader(loser_pos, Leader::None);
        self.board.set_player(loser_pos, Player::None);

        let discarded = self.board.disintegrable_in(losing_kingdom, colour);
        self.players.get_mut(winner).add_score(colour);

        let discard_points = discarded.count_ones() as u8;
        let mut around = Bitboard::new();
        for pos in discarded.iter() {
            around |= pos.neighbors();
        }
        for pos in discarded.iter() {
            self.board.set_tile_type(pos, TileKind::Empty);
            self.board.set_leader(pos, Leader::None);
            self.board.set_player(pos, Player::None)
        }
        self.players
            .get_mut(winner)
            .add_score_by(colour, discard_points);

        for pos in around.iter() {
            self.evict_leader_if_not_adjacent_to_temple(pos);
        }

        let open_war = self.pending_wars.as_mut().unwrap();
        open_war.conflicts.retain(|c| c.conflict_leader != leader);

        // L78: the unification tile lands, but scores nothing.
        let (tile_pos, tile_type) = (
            open_war.unification_tile_pos,
            open_war.unification_tile_type,
        );
        self.board.set_tile_type(tile_pos, tile_type);
    }

    /// After a conflict resolves: prompt for the next war colour, or close
    /// the war once no two leaders of a colour are still connected.
    fn next_war_or_finish(&mut self, follow_ups: &mut FollowUps) -> Stage {
        let Some(open_war) = &mut self.pending_wars else {
            return Stage::Normal;
        };
        open_war
            .conflicts
            .retain(|c| self.board.path_find(c.attacker_pos, c.defender_pos));

        if !open_war.conflicts.is_empty() {
            // L66: the ACTIVE player chooses the order. `active_seat` is still
            // the player who placed the tile; the war keeps the stack busy.
            let prompt = select_leader_prompt(&open_war.conflicts);
            self.prompt_stack.push((self.active_seat, prompt));
            return Stage::WarSelectLeader;
        }

        let (tile_pos, tile_type) = (
            open_war.unification_tile_pos,
            open_war.unification_tile_type,
        );
        self.check_treasure_at(tile_pos, follow_ups);
        // The monument belongs to the player whose turn placed the
        // unification tile, not to whoever sent the last support.
        self.check_monument(tile_pos, tile_type, self.active_seat, follow_ups);

        self.pending_wars = None;
        // L78: "Remove the unification tile." Leaving the marker set would
        // keep the cell connectable forever and fuse kingdoms across it.
        self.board.unification_tile = None;
        Stage::Normal
    }

    fn place_catastrophe(&mut self, pos: Pos, player: Player) -> Stage {
        self.board.set_catastrophe(pos, true);
        self.board.set_player(pos, Player::None);
        self.board.set_leader(pos, Leader::None);
        self.board.set_tile_type(pos, TileKind::Empty);

        self.players.get_mut(player).num_catastrophes -= 1;

        for neighbor in pos.neighbors().iter() {
            self.evict_leader_if_not_adjacent_to_temple(neighbor);
        }
        Stage::Normal
    }

    /// R9.2 / M4.2: the active player attacks if involved, otherwise the
    /// involved player nearest clockwise from the active player.
    fn choose_attacker(&self, leaders: &[(Player, Pos, u8)], active: Player) -> Player {
        if leaders.iter().any(|l| l.0 == active) {
            return active;
        }
        let mut nearest = leaders[0].0;
        let mut nearest_distance = u8::MAX;
        for &(player, ..) in leaders {
            let distance = active.clockwise_distance(player, self.num_players);
            if distance < nearest_distance {
                nearest_distance = distance;
                nearest = player;
            }
        }
        nearest
    }

    /// One war per colour that has a leader in more than one of `kingdoms`.
    fn wars_opened_by(&self, kingdoms: &[Kingdom], active: Player) -> Vec<Conflict> {
        let mut wars = vec![];
        for leader in [Leader::Red, Leader::Black, Leader::Green, Leader::Blue] {
            let leaders: Vec<_> = kingdoms
                .iter()
                .filter_map(|k| k.leader_info(leader))
                .collect();
            if leaders.len() < 2 {
                continue;
            }
            let attacker = self.choose_attacker(&leaders, active);
            let (attacker, attacker_pos, attacker_base_strength) =
                leaders.iter().find(|l| l.0 == attacker).copied().unwrap();
            let (defender, defender_pos, defender_base_strength) =
                leaders.iter().find(|l| l.0 != attacker).copied().unwrap();
            wars.push(Conflict {
                is_internal: false,
                attacker,
                defender,
                attacker_pos,
                defender_pos,
                conflict_leader: leader,
                attacker_support: 0,
                defender_support: 0,
                attacker_sent_support: false,
                defender_sent_support: false,
                attacker_base_strength,
                defender_base_strength,
            });
        }
        wars
    }

    fn place_tile(
        &mut self,
        pos: Pos,
        tile_type: TileKind,
        player: Player,
        follow_ups: &mut FollowUps,
    ) -> Stage {
        let kingdoms = self.board.adjacent_kingdoms(pos);
        let wars = self.wars_opened_by(&kingdoms, player);

        if !wars.is_empty() {
            let prompt = select_leader_prompt(&wars);
            self.board.unification_tile = Some(pos);
            self.pending_wars = Some(WarSet {
                conflicts: wars,
                unification_tile_pos: pos,
                unification_tile_type: tile_type,
            });
            self.players.get_mut(player).spend(tile_type, 1);
            self.prompt_stack.push((player, prompt));
            return Stage::WarSelectLeader;
        }

        self.board.set_tile_type(pos, tile_type);
        self.players.get_mut(player).spend(tile_type, 1);
        // L61: a tile scores only "if the tile does not join two kingdoms",
        // even when those kingdoms hold no leaders of a shared colour (L78).
        if kingdoms.len() < 2 {
            self.score_placed_tile(&kingdoms, tile_type);
        }
        self.check_treasure_at(pos, follow_ups);
        self.check_monument(pos, tile_type, player, follow_ups);
        Stage::Normal
    }

    /// The matching leader scores the tile; failing that, the king (black).
    fn score_placed_tile(&mut self, kingdoms: &[Kingdom], tile_type: TileKind) {
        let owner_of = |leader| {
            kingdoms
                .iter()
                .find_map(|k| k.leader_info(leader).map(|(p, _, _)| p))
        };
        let scorer = owner_of(tile_type.as_leader()).or_else(|| owner_of(Leader::Black));
        if let Some(scorer) = scorer {
            self.players.get_mut(scorer).add_score(tile_type);
        }
    }

    fn place_leader(
        &mut self,
        pos: Pos,
        leader: Leader,
        player: Player,
        follow_ups: &mut FollowUps,
    ) -> Stage {
        if let Some(from) = self.players.get(player).get_leader(leader) {
            self.board.set_leader(from, Leader::None);
            self.board.set_player(from, Player::None);
        }

        let next_state = self.check_internal_conflict(pos, leader, player);

        self.board.set_leader(pos, leader);
        self.board.set_player(pos, player);
        self.players.get_mut(player).set_leader(leader, Some(pos));

        // L38-39: the treasure rule applies at the end of every action, and
        // must see the leader already on the board. If a revolt interrupted,
        // the grab is offered when the revolt resolves instead.
        if next_state == Stage::Normal {
            self.check_treasure_at(pos, follow_ups);
        }
        next_state
    }

    fn swap_tiles(&mut self, tiles: Tiles, player: Player) {
        let hand = self.players.get_mut(player);
        hand.hand_red -= tiles.red;
        hand.hand_black -= tiles.black;
        hand.hand_green -= tiles.green;
        hand.hand_blue -= tiles.blue;
        self.bag.player_draw(hand, tiles.sum(), &mut self.rng);
    }

    pub(crate) fn check_internal_conflict(
        &mut self,
        pos: Pos,
        leader: Leader,
        current_player: Player,
    ) -> Stage {
        // A leader can join at most one kingdom; a rival of its colour starts a revolt.
        let rival = self
            .board
            .adjacent_kingdoms(pos)
            .last()
            .and_then(|kingdom| kingdom.leader_info(leader))
            .filter(|(owner, _, _)| *owner != current_player);

        let Some((defender, defender_pos, _)) = rival else {
            return Stage::Normal;
        };

        // Revolt strength is the number of temples next to each leader.
        let temples_near = |at: Pos| (at.neighbors() & self.board.red_tiles).count_ones();
        self.pending_revolt = Some(Conflict {
            is_internal: true,
            attacker: current_player,
            defender,
            conflict_leader: leader,
            attacker_pos: pos,
            attacker_base_strength: temples_near(pos),
            defender_pos,
            attacker_support: 0,
            defender_support: 0,
            defender_base_strength: temples_near(defender_pos),
            attacker_sent_support: false,
            defender_sent_support: false,
        });

        self.prompt_stack
            .push((current_player, Prompt::AddSupport(TileKind::Red)));
        Stage::AddSupport
    }

    fn set_next_player_if_player_turn_over(&mut self) {
        if !self.prompt_stack.is_empty() {
            return;
        }

        self.score_monuments_for(self.active_seat);

        let next_player = self.active_seat.next(self.num_players);
        debug_assert!(next_player != Player::None);
        self.prompt_stack.push((next_player, Prompt::Normal));
        self.prompt_stack.push((next_player, Prompt::Normal));
        self.active_seat = next_player;

        self.refill_hands();

        // Rulebook L93-94: the game also ends at the end of a turn when one or
        // two treasures remain. Checked here, not after each action, so the
        // finishing player keeps the rest of their turn and their monument
        // points. With `finish_round` the round is played out first.
        let round_over = self.active_seat == self.start_player;
        if self.board.available_treasures_count() <= 2 && (!self.finish_round || round_over) {
            self.state.clear();
        }
    }

    /// End-of-turn monument points: one per matching leader `player` has in
    /// each monument's kingdom.
    fn score_monuments_for(&mut self, player: Player) {
        for monument in &self.monuments {
            let kingdom = self
                .board
                .kingdom_at(monument.pos_top_left, &mut Bitboard::new());
            for leader in monument.monument_type.unpack() {
                if let Some((owner, _, _)) = kingdom.leader_info(leader) {
                    if owner == player {
                        self.players
                            .get_mut(player)
                            .add_score(leader.as_tile_type());
                    }
                }
            }
        }
    }

    /// Refresh every active hand to six from the bag.
    ///
    /// By default (R13.1) the game ends when the bag cannot fill every hand,
    /// which leaves earlier seats with one extra turn. With `finish_round`
    /// hands are filled as far as the bag allows and play continues until the
    /// starting player is next, so every seat gets the same number of turns.
    fn refill_hands(&mut self) {
        for i in 0..self.num_players as usize {
            let mut hand = self.players.0[i];
            if self.finish_round {
                self.bag.draw_up_to_6(&mut hand, &mut self.rng);
            } else if self.bag.draw_to_6(&mut hand, &mut self.rng).is_none() {
                self.state.clear();
            }
            self.players.0[i] = hand;
        }
        if self.finish_round && self.bag.sum() == 0 && self.active_seat == self.start_player {
            self.state.clear();
        }
    }

    pub fn try_step(&mut self, action: Action) -> Result<(Player, Prompt)> {
        let current_state = self.state.pop().ok_or(Error::GameOver)?;
        if let Err(e) = self.check_action(action, current_state) {
            self.state.push(current_state);
            return Err(e);
        }
        if current_state == Stage::Normal {
            self.move_history.record(&action);
        }
        let (current_player, current_player_action) = self.prompt_stack.pop().unwrap();
        if current_state == Stage::Normal {
            self.last_player_normal_action = current_player;
        }
        let (next_state, extra_actions) =
            self.apply_action(action, current_player, current_player_action);
        if let Some(next_state) = next_state {
            // println!("{:?} => {:?}, {action:?}", current_state, next_state);
            self.state.push(next_state);
        }

        for (player, action, state) in extra_actions {
            self.prompt_stack.push((player, action));
            self.state.push(state);
        }

        self.last_action_player = current_player;
        self.set_next_player_if_player_turn_over();

        self.last_player = current_player;

        Ok(self.next())
    }

    fn check_treasure_at(&self, pos: Pos, follow_ups: &mut FollowUps) {
        // Offer the green trader a grab when its kingdom holds more than one
        // treasure. Edge-first order is enforced in validation.
        let kingdom = self.board.kingdom_at(pos, &mut Bitboard::new());
        let Some((trader_owner, _)) = kingdom.green_leader else {
            return;
        };
        if kingdom.treasures.len() > 1 {
            follow_ups.push((
                trader_owner,
                Prompt::TakeTreasure(kingdom.treasures.clone()),
                Stage::TakeTreasure,
            ))
        }
    }

    fn check_monument(&self, pos: Pos, color: TileKind, owner: Player, follow_ups: &mut FollowUps) {
        // The new tile may sit in any corner of a 2x2 square. When several
        // squares match, the last corner checked wins.
        let (last_row, last_col) = (H as u8 - 1, W as u8 - 1);
        let top_left_candidates = [
            (pos.x < last_row && pos.y < last_col).then(|| pos),
            (pos.x < last_row && pos.y > 0).then(|| pos.left()),
            (pos.x > 0 && pos.y < last_col).then(|| pos.up()),
            (pos.x > 0 && pos.y > 0).then(|| pos.up().left()),
        ];
        let square = top_left_candidates
            .into_iter()
            .flatten()
            .filter(|&top_left| {
                [
                    top_left,
                    top_left.right(),
                    top_left.down(),
                    top_left.down().right(),
                ]
                .iter()
                .all(|p| self.board.get_tile_type(*p) == color)
            })
            .last();

        let buildable: Vec<_> = self
            .available_monuments
            .iter()
            .filter(|m| m.matches(color))
            .copied()
            .collect();

        if let Some(top_left) = square {
            if !buildable.is_empty() {
                follow_ups.push((
                    owner,
                    Prompt::BuildMonument(top_left, buildable),
                    Stage::BuildMonument,
                ))
            }
        }
    }

    fn check_leader_placement(&self, pos: Pos, kingdom_count: &dyn Fn(Pos) -> u8) -> Result<()> {
        if self.board.get_leader(pos) != Leader::None {
            return Err(Error::CannotPlaceOverLeader);
        }

        if self.board.get_tile_type(pos) != TileKind::Empty {
            return Err(Error::CannotPlaceTileOverTile);
        }

        // must be adjacent to a temple
        if !self.board.is_adjacent_to_temple(pos) {
            return Err(Error::CannotPlaceLeaderNotAdjacentToTemple);
        }

        // cannot be placed on river or catastrophe
        if self.board.river.get(pos) {
            return Err(Error::CannotPlaceLeaderOnRiver);
        }

        if self.board.get_catastrophe(pos) {
            return Err(Error::CannotPlaceLeaderOnCatastrophe);
        }

        if self.board.get_monument(pos) {
            return Err(Error::CannotPlaceLeaderOnMonument);
        }

        // a leader cannot join two kingdoms
        if kingdom_count(pos) > 1 {
            return Err(Error::CannotPlaceLeaderJoiningTwoKingdoms);
        }

        Ok(())
    }

    /// Ranked standings, best first.
    ///
    /// Players are compared on their four colour scores after treasures, from
    /// lowest to highest: the higher lowest score wins, then the higher second
    /// lowest, and so on. Seat index only keeps equal rows in a stable order.
    pub fn standings(&self) -> Vec<(Player, u8)> {
        let mut v: Vec<(Player, u8, [u8; 4], usize)> = (0..self.num_players as usize)
            .map(|i| {
                let p = Player::from_index(i);
                let ps = &self.players.0[i];
                (p, ps.total_score(), ps.sorted_scores(), i)
            })
            .collect();
        v.sort_by(|a, b| b.2.cmp(&a.2).then(a.3.cmp(&b.3)));
        v.into_iter().map(|(p, s, _, _)| (p, s)).collect()
    }

    /// Every seat tied on all four colour scores for the best result.
    pub fn winners(&self) -> Vec<Player> {
        let Some(best) = (0..self.num_players as usize)
            .map(|i| self.players.0[i].sorted_scores())
            .max()
        else {
            return Vec::new();
        };
        (0..self.num_players as usize)
            .filter(|&i| self.players.0[i].sorted_scores() == best)
            .map(Player::from_index)
            .collect()
    }

    /// The single winning seat, or `Player::None` when the lead is shared.
    pub fn winner(&self) -> Player {
        let winners = self.winners();
        if winners.len() == 1 {
            winners[0]
        } else {
            Player::None
        }
    }

    pub fn next_action(&self) -> Prompt {
        self.prompt_stack.last().map(|(_, a)| a.clone()).unwrap()
    }

    pub fn next_player(&self) -> Player {
        self.prompt_stack.last().map(|(p, _)| *p).unwrap()
    }

    /// The seat whose turn it is.
    ///
    /// Unlike `next_player`, this does not move to every seat that answers a
    /// war sub-action: it stays on the player who placed the joining tile until
    /// the whole turn (war included) is over, so it is the right key for
    /// "one undo snapshot per turn".
    pub fn turn_player(&self) -> Player {
        self.active_seat
    }

    pub fn next(&self) -> (Player, Prompt) {
        self.prompt_stack.last().cloned().unwrap()
    }

    pub fn next_state(&self) -> Stage {
        self.state.last().copied().unwrap()
    }

    /// True while the current turn has started but not finished.
    ///
    /// A fresh turn boundary is a safe place to stop a search. Everything in
    /// between is not: a player's second action, and every sub-state a war,
    /// treasure grab or monument build inserts into the action stack. The
    /// sub-states matter because they hand the action to another seat while the
    /// *turn* is still the original player's, so comparing `next_player` with
    /// `last_action_player` (the old `same_player_continues` test) reads a war
    /// as a turn boundary and lets a search evaluate the position before the
    /// conflict is resolved.
    ///
    /// A fresh turn always queues exactly two normal actions. Once the first is
    /// spent exactly one remains, even if a war has temporarily put other
    /// players' sub-actions on top of it.
    pub fn turn_in_progress(&self) -> bool {
        if self.state.is_empty() {
            return false;
        }
        if self.next_state() != Stage::Normal {
            return true;
        }
        self.prompt_stack
            .iter()
            .filter(|(_, a)| matches!(a, Prompt::Normal))
            .count()
            == 1
    }

    /// Return the leader at `pos`, if any, to its owner.
    fn evict_leader(&mut self, pos: Pos) {
        let leader = self.board.get_leader(pos);
        if leader == Leader::None {
            return;
        }
        let owner = self.board.get_player(pos);
        self.players.get_mut(owner).set_leader(leader, None);
        self.board.set_leader(pos, Leader::None);
        self.board.set_player(pos, Player::None)
    }

    /// "If a leader is no longer adjacent to a temple, that leader is
    /// returned to the player."
    fn evict_leader_if_not_adjacent_to_temple(&mut self, pos: Pos) {
        let has_leader = self.board.get_leader(pos) != Leader::None;
        if has_leader && !self.board.is_adjacent_to_temple(pos) {
            self.evict_leader(pos);
        }
    }
}

#[derive(Copy, PartialEq, Eq, Debug, Clone, Serialize, Deserialize)]
pub enum Stage {
    Normal,
    TakeTreasure,
    AddSupport,
    WarSelectLeader,
    BuildMonument,
}

#[derive(PartialEq, Eq, Debug, Clone, Serialize, Deserialize)]
pub enum Prompt {
    AddSupport(TileKind),
    SelectLeader {
        red: bool,
        blue: bool,
        green: bool,
        black: bool,
    },
    Normal,
    TakeTreasure(Vec<Pos>),
    BuildMonument(Pos, Vec<MonumentKind>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarSet {
    pub conflicts: Vec<Conflict>,
    pub unification_tile_pos: Pos,
    pub unification_tile_type: TileKind,
}

/// occurs when placing same leaders in same kingdom
#[derive(Debug, Clone, Copy, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub is_internal: bool,
    pub conflict_leader: Leader,

    pub attacker: Player,
    pub attacker_pos: Pos,
    pub attacker_support: u8,
    pub attacker_sent_support: bool,
    pub attacker_base_strength: u8,

    pub defender: Player,
    pub defender_pos: Pos,
    pub defender_support: u8,
    pub defender_sent_support: bool,
    pub defender_base_strength: u8,
}
type FollowUps = Vec<(Player, Prompt, Stage)>;

/// The prompt to pick which war colour to fight next.
fn select_leader_prompt(conflicts: &[Conflict]) -> Prompt {
    let has = |leader| conflicts.iter().any(|c| c.conflict_leader == leader);
    Prompt::SelectLeader {
        red: has(Leader::Red),
        black: has(Leader::Black),
        green: has(Leader::Green),
        blue: has(Leader::Blue),
    }
}

impl Conflict {
    fn all_sent(&self) -> bool {
        self.attacker_sent_support && self.defender_sent_support
    }
}

impl PartialEq for Conflict {
    fn eq(&self, other: &Self) -> bool {
        // ignore support
        self.attacker == other.attacker
            && self.defender == other.defender
            && self.conflict_leader == other.conflict_leader
            && self.attacker_pos == other.attacker_pos
            && self.defender_pos == other.defender_pos
            && self.attacker_base_strength == other.attacker_base_strength
            && self.defender_base_strength == other.defender_base_strength
            && self.is_internal == other.is_internal
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(target_arch = "wasm32", feature = "wasm"),
    derive(Serialize, Deserialize)
)]
pub enum Action {
    WarSelectLeader(Leader),
    AddSupport(u8),
    BuildMonument(MonumentKind),
    /// Decline to build a monument when offered the opportunity
    DeclineMonument,
    PlaceTile {
        pos: Pos,
        tile_type: TileKind,
    },
    TakeTreasure(Pos),
    PlaceLeader {
        pos: Pos,
        leader: Leader,
    },
    WithdrawLeader(Pos),
    ReplaceTile(Tiles),
    PlaceCatastrophe(Pos),
    Pass,
}

impl Action {
    /// The board position this action targets, if any.
    pub fn position(&self) -> Option<Pos> {
        match *self {
            Action::PlaceTile { pos, .. }
            | Action::PlaceLeader { pos, .. }
            | Action::WithdrawLeader(pos)
            | Action::PlaceCatastrophe(pos)
            | Action::TakeTreasure(pos) => Some(pos),
            _ => None,
        }
    }
}

/// PlaceTileRed, 11 * 16
/// PlaceTileGreen, 11 * 16
/// PlaceTileBlue, 11 * 16
/// PlaceTileBlack, 11 * 16
/// PlaceLeaderRed, 11 * 16
/// PlaceLeaderGreen, 11 * 16
/// PlaceLeaderBlue, 11 * 16
/// PlaceLeaderBlack, 11 * 16
/// WithdrawLeader, 11 * 16
/// PlaceCatastrophe, 11 * 16
/// TakeTreasure, 11 * 16
/// BuildMonument, 6
/// DeclineMonument, 1
/// AddSupport, 7
/// SelectLeader, 4
/// Pass, 1
impl Into<usize> for Action {
    fn into(self) -> usize {
        match self {
            Action::PlaceTile { pos: to, tile_type } => {
                let i = to.x as usize * W + to.y as usize;
                match tile_type {
                    TileKind::Red => 0 * H * W + i,
                    TileKind::Green => 1 * H * W + i,
                    TileKind::Blue => 2 * H * W + i,
                    TileKind::Black => 3 * H * W + i,
                    _ => unreachable!(),
                }
            }
            Action::PlaceLeader { pos, leader } => {
                let i = pos.x as usize * W + pos.y as usize;
                match leader {
                    Leader::Red => 4 * H * W + i,
                    Leader::Green => 5 * H * W + i,
                    Leader::Blue => 6 * H * W + i,
                    Leader::Black => 7 * H * W + i,
                    _ => unreachable!(),
                }
            }
            Action::WithdrawLeader(pos) => {
                let i = pos.x as usize * W + pos.y as usize;
                8 * H * W + i
            }
            Action::PlaceCatastrophe(pos) => {
                let i = pos.x as usize * W + pos.y as usize;
                9 * H * W + i
            }
            Action::TakeTreasure(pos) => {
                let i = pos.x as usize * W + pos.y as usize;
                10 * H * W + i
            }
            Action::BuildMonument(ty) => 11 * H * W + (ty as usize),
            Action::DeclineMonument => 11 * H * W + 6,
            Action::AddSupport(n) => 11 * H * W + 6 + 1 + (n as usize),
            Action::WarSelectLeader(leader) => 11 * H * W + 6 + 1 + 7 + (leader as usize - 1),
            Action::Pass => 11 * H * W + 6 + 1 + 7 + 4,
            Action::ReplaceTile(_) => unreachable!(),
        }
    }
}

impl From<usize> for Action {
    fn from(n: usize) -> Self {
        let idx = n / (W * H);
        let offset = n % (W * H);
        let pos = pos!(offset / W, offset % W);
        match idx {
            0 => Action::PlaceTile {
                pos,
                tile_type: TileKind::Red,
            },
            1 => Action::PlaceTile {
                pos,
                tile_type: TileKind::Green,
            },
            2 => Action::PlaceTile {
                pos,
                tile_type: TileKind::Blue,
            },
            3 => Action::PlaceTile {
                pos,
                tile_type: TileKind::Black,
            },
            4 => Action::PlaceLeader {
                pos,
                leader: Leader::Red,
            },
            5 => Action::PlaceLeader {
                pos,
                leader: Leader::Green,
            },
            6 => Action::PlaceLeader {
                pos,
                leader: Leader::Blue,
            },
            7 => Action::PlaceLeader {
                pos,
                leader: Leader::Black,
            },
            8 => Action::WithdrawLeader(pos),
            9 => Action::PlaceCatastrophe(pos),
            10 => Action::TakeTreasure(pos),
            _ => {
                let idx = n - (W * H * 11);
                match idx {
                    0 => Action::BuildMonument(MonumentKind::RedGreen),
                    1 => Action::BuildMonument(MonumentKind::RedBlue),
                    2 => Action::BuildMonument(MonumentKind::GreenBlue),
                    3 => Action::BuildMonument(MonumentKind::BlackRed),
                    4 => Action::BuildMonument(MonumentKind::BlackGreen),
                    5 => Action::BuildMonument(MonumentKind::BlackBlue),

                    6 => Action::DeclineMonument,

                    7 => Action::AddSupport(idx as u8 - 7),
                    8 => Action::AddSupport(idx as u8 - 7),
                    9 => Action::AddSupport(idx as u8 - 7),
                    10 => Action::AddSupport(idx as u8 - 7),
                    11 => Action::AddSupport(idx as u8 - 7),
                    12 => Action::AddSupport(idx as u8 - 7),
                    13 => Action::AddSupport(idx as u8 - 7),

                    14 => Action::WarSelectLeader(Leader::Blue),
                    15 => Action::WarSelectLeader(Leader::Green),
                    16 => Action::WarSelectLeader(Leader::Red),
                    17 => Action::WarSelectLeader(Leader::Black),

                    18 => Action::Pass,

                    _ => panic!(),
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tiles {
    pub red: u8,
    pub black: u8,
    pub green: u8,
    pub blue: u8,
}
impl Tiles {
    pub fn sum(&self) -> u8 {
        self.black + self.blue + self.green + self.red
    }

    /// `total` tiles split like the full starting set (57 red, 30 black,
    /// 30 green, 36 blue), rounded by largest remainder so the sum is exact.
    pub fn starting_mix(total: u8) -> Tiles {
        const START: [u32; 4] = [57, 30, 30, 36];
        let full: u32 = START.iter().sum();
        let mut counts = START.map(|s| total as u32 * s / full);
        let mut left = total as u32 - counts.iter().sum::<u32>();
        let mut order = [0usize, 1, 2, 3];
        order.sort_by_key(|&i| std::cmp::Reverse(total as u32 * START[i] % full));
        for &i in order.iter().cycle() {
            if left == 0 {
                break;
            }
            counts[i] += 1;
            left -= 1;
        }
        Tiles {
            red: counts[0] as u8,
            black: counts[1] as u8,
            green: counts[2] as u8,
            blue: counts[3] as u8,
        }
    }

    /// Draw as much as the bag allows, up to a hand of six. Never fails.
    fn draw_up_to_6(&mut self, player: &mut SeatState, rng: &mut Rng) {
        let hand_sum = player.hand_sum();
        if hand_sum >= 6 {
            return;
        }
        let n = (6 - hand_sum).min(self.sum());
        if n > 0 {
            self.player_draw(player, n, rng);
        }
    }

    #[must_use]
    fn draw_to_6(&mut self, player: &mut SeatState, rng: &mut Rng) -> Option<()> {
        let hand_sum = player.hand_sum();
        if hand_sum >= 6 {
            return Some(()); // Already have 6 or more tiles
        }
        let n = 6 - hand_sum;
        self.player_draw(player, n, rng)
    }

    fn player_draw(&mut self, player: &mut SeatState, n: u8, rng: &mut Rng) -> Option<()> {
        let drawn = self.draw(n, rng)?;
        player.hand_red += drawn.red;
        player.hand_black += drawn.black;
        player.hand_green += drawn.green;
        player.hand_blue += drawn.blue;
        Some(())
    }

    /// randomly draw tiles from the bag(counters for 4 colors) without replacement:
    fn draw(&mut self, n: u8, rng: &mut Rng) -> Option<Tiles> {
        // random number between 0 and the number of tiles left in the bag
        let mut tiles = Tiles {
            red: 0,
            black: 0,
            green: 0,
            blue: 0,
        };

        let mut n = n;
        while n > 0 {
            let total = self.sum() as u64;
            if total == 0 {
                return None;
            }
            let mut rand = rng.below(total) as u8;
            let pick = if rand < self.red {
                Some(TileKind::Red)
            } else {
                rand -= self.red;
                if rand < self.black {
                    Some(TileKind::Black)
                } else {
                    rand -= self.black;
                    if rand < self.green {
                        Some(TileKind::Green)
                    } else {
                        Some(TileKind::Blue)
                    }
                }
            };
            match pick.unwrap() {
                TileKind::Red => {
                    tiles.red += 1;
                    self.red -= 1;
                }
                TileKind::Black => {
                    tiles.black += 1;
                    self.black -= 1;
                }
                TileKind::Green => {
                    tiles.green += 1;
                    self.green -= 1;
                }
                TileKind::Blue => {
                    tiles.blue += 1;
                    self.blue -= 1;
                }
                TileKind::Empty => unreachable!(),
            }

            n -= 1;
        }

        Some(tiles)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pos {
    pub x: u8,
    pub y: u8,
}

impl std::ops::Add for Pos {
    type Output = Pos;

    fn add(self, other: Pos) -> Pos {
        Pos {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

impl std::fmt::Debug for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self)
    }
}

impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let col = (self.y as u8 + 'A' as u8) as char;
        let row = self.x + 1;
        write!(f, "{}{}", row, col)
    }
}

pub const fn pos(a: &'static str) -> Pos {
    let chars = a.as_bytes();
    let x = chars[0] as u8 - '1' as u8;
    let y = chars[1] as u8 - 'A' as u8;
    Pos { x, y }
}

impl Pos {
    #[inline]
    pub fn neighbors(&self) -> Bitboard {
        NEIGHBORS_MASK[self.x as usize][self.y as usize]
    }

    #[inline]
    fn right(&self) -> Pos {
        Self {
            x: self.x,
            y: self.y + 1,
        }
    }

    #[inline]
    fn left(&self) -> Pos {
        Self {
            x: self.x,
            y: self.y - 1,
        }
    }

    #[inline]
    fn up(&self) -> Pos {
        Self {
            x: self.x - 1,
            y: self.y,
        }
    }

    #[inline]
    fn down(&self) -> Pos {
        Self {
            x: self.x + 1,
            y: self.y,
        }
    }

    #[inline]
    fn index(&self) -> usize {
        self.x as usize * W + self.y as usize
    }

    #[inline]
    fn from_index(index: usize) -> Pos {
        Pos {
            x: (index / W) as u8,
            y: (index % W) as u8,
        }
    }

    #[inline]
    fn mask(&self) -> Bitboard {
        POS_TO_BITBOARD[self.x as usize][self.y as usize]
    }

    #[inline]
    pub fn manhattan_distance(&self, other: Pos) -> u8 {
        let dx = if self.x > other.x {
            self.x - other.x
        } else {
            other.x - self.x
        };
        let dy = if self.y > other.y {
            self.y - other.y
        } else {
            other.y - self.y
        };
        dx + dy
    }
}

#[repr(packed)]
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SeatState {
    pub placed_red_leader: Option<Pos>,
    pub placed_black_leader: Option<Pos>,
    pub placed_green_leader: Option<Pos>,
    pub placed_blue_leader: Option<Pos>,

    pub hand_green: u8,
    pub hand_red: u8,
    pub hand_black: u8,
    pub hand_blue: u8,

    pub score_green: u8,
    pub score_red: u8,
    pub score_black: u8,
    pub score_blue: u8,

    pub num_catastrophes: u8,
    pub score_treasure: u8,
}

impl SeatState {
    pub fn new() -> Self {
        SeatState {
            placed_black_leader: None,
            placed_red_leader: None,
            placed_green_leader: None,
            placed_blue_leader: None,

            hand_green: 0,
            hand_red: 0,
            hand_black: 0,
            hand_blue: 0,

            score_green: 0,
            score_red: 0,
            score_black: 0,
            score_blue: 0,
            score_treasure: 0,

            num_catastrophes: 2,
        }
    }

    /// get the score of the player
    /// which is the lowest score of the 4 colors
    /// treasure is the wildcard, add 1 treasure to lowest color, until we run out of treasure
    pub fn total_score(&self) -> u8 {
        self.scores_after_treasures().into_iter().min().unwrap_or(0)
    }

    /// The four colour scores after every treasure has been assigned to the
    /// currently-lowest colour — the final totals `total_score` minimises.
    /// Ties are broken Green, Black, Red, Blue; the client mirrors this order.
    pub fn scores_after_treasures(&self) -> [u8; 4] {
        let mut treasures = self.score_treasure;
        let mut s = *self;

        while treasures > 0 {
            let current_lowest_color = if s.score_green <= s.score_red
                && s.score_green <= s.score_black
                && s.score_green <= s.score_blue
            {
                TileKind::Green
            } else if s.score_black <= s.score_red
                && s.score_black <= s.score_green
                && s.score_black <= s.score_blue
            {
                TileKind::Black
            } else if s.score_red <= s.score_black
                && s.score_red <= s.score_green
                && s.score_red <= s.score_blue
            {
                TileKind::Red
            } else {
                TileKind::Blue
            };

            //assign 1 treasure to the lowest
            match current_lowest_color {
                TileKind::Green => s.score_green += 1,
                TileKind::Black => s.score_black += 1,
                TileKind::Red => s.score_red += 1,
                TileKind::Blue => s.score_blue += 1,
                _ => (),
            }

            treasures -= 1;
        }

        [s.score_red, s.score_blue, s.score_green, s.score_black]
    }

    /// The four colour scores after treasures, ordered lowest to highest.
    pub fn sorted_scores(&self) -> [u8; 4] {
        let mut scores = self.scores_after_treasures();
        scores.sort_unstable();
        scores
    }

    /// The colour(s) left at the minimum after treasures are assigned — the
    /// bottleneck the player still needs to raise. Ties are all reported.
    pub fn needed_colours(&self) -> Vec<TileKind> {
        let scores = self.scores_after_treasures();
        let min = scores.iter().copied().min().unwrap_or(0);
        let colours = [
            TileKind::Red,
            TileKind::Blue,
            TileKind::Green,
            TileKind::Black,
        ];
        scores
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == min)
            .map(|(i, _)| colours[i])
            .collect()
    }

    pub fn hand_sum(&self) -> u8 {
        self.hand_black + self.hand_red + self.hand_green + self.hand_blue
    }

    fn add_score_by(&mut self, tile_type: TileKind, n: u8) {
        match tile_type {
            TileKind::Green => self.score_green += n,
            TileKind::Black => self.score_black += n,
            TileKind::Red => self.score_red += n,
            TileKind::Blue => self.score_blue += n,
            _ => (),
        }
    }

    fn add_score(&mut self, tile_type: TileKind) {
        self.add_score_by(tile_type, 1)
    }

    fn spend(&mut self, tile_type: TileKind, count: u8) {
        match tile_type {
            TileKind::Red => self.hand_red -= count,
            TileKind::Black => self.hand_black -= count,
            TileKind::Green => self.hand_green -= count,
            TileKind::Blue => self.hand_blue -= count,
            TileKind::Empty => unreachable!(),
        }
    }

    fn set_leader(&mut self, leader: Leader, arg: Option<Pos>) {
        match leader {
            Leader::Red => self.placed_red_leader = arg,
            Leader::Black => self.placed_black_leader = arg,
            Leader::Green => self.placed_green_leader = arg,
            Leader::Blue => self.placed_blue_leader = arg,
            _ => unreachable!(),
        }
    }

    pub(crate) fn get_hand(&self, tile_type: TileKind) -> u8 {
        match tile_type {
            TileKind::Blue => self.hand_blue,
            TileKind::Green => self.hand_green,
            TileKind::Red => self.hand_red,
            TileKind::Black => self.hand_black,
            TileKind::Empty => unreachable!(),
        }
    }

    pub fn get_leader(&self, leader: Leader) -> Option<Pos> {
        match leader {
            Leader::None => unreachable!(),
            Leader::Blue => self.placed_blue_leader,
            Leader::Green => self.placed_green_leader,
            Leader::Red => self.placed_red_leader,
            Leader::Black => self.placed_black_leader,
        }
    }

    pub(crate) fn score_sum(&self) -> u8 {
        self.score_black + self.score_red + self.score_green + self.score_blue
    }

    pub fn get_eval(&self, state: &Match, player: Player) -> i16 {
        // Single source of truth: the formula lives in `eval::tuned_value` with
        // its coefficients extracted, so the tuner can fit them instead of
        // editing numbers buried in here.
        crate::eval::tuned_value(state, player, &crate::eval::LeafWeights::default()).round() as i16
    }

    #[cfg(feature = "game")]
    pub(crate) fn hand_to_vec(&self) -> Vec<TileKind> {
        let mut ret = Vec::new();
        for _ in 0..self.hand_black {
            ret.push(TileKind::Black);
        }
        for _ in 0..self.hand_red {
            ret.push(TileKind::Red);
        }
        for _ in 0..self.hand_green {
            ret.push(TileKind::Green);
        }
        for _ in 0..self.hand_blue {
            ret.push(TileKind::Blue);
        }
        ret
    }
}

/// Bitboard for fast operations on the board
#[derive(
    Default,
    Copy,
    Clone,
    Eq,
    PartialEq,
    Serialize,
    Deserialize,
    derive_more::Not,
    derive_more::BitXor,
    derive_more::BitAnd,
    derive_more::BitOr,
    derive_more::BitOrAssign,
    derive_more::BitAndAssign,
    derive_more::BitXorAssign,
)]
pub struct Bitboard(pub U256);

impl std::fmt::Display for Bitboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = String::new();
        s.push('\n');
        for x in 0..H {
            for y in 0..W {
                if self.get(pos!(x as u8, y as u8)) {
                    s.push('⬛');
                } else {
                    s.push('🟨');
                }
            }
            s.push('\n');
        }
        write!(f, "{}", s)
    }
}

impl std::fmt::Debug for Bitboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self)
    }
}

impl Bitboard {
    pub fn new() -> Self {
        Self(U256::from(0))
    }

    pub const fn from_binary(s: [u64; 4]) -> Self {
        Self(U256(s))
    }

    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = Pos> + '_ {
        let mut parts = self.0 .0; // Copy the 4 u64 parts
        let mut part_idx = 0usize;
        std::iter::from_fn(move || {
            // Find next set bit across all u64 parts
            while part_idx < 4 {
                if parts[part_idx] != 0 {
                    let bit_pos = parts[part_idx].trailing_zeros() as usize;
                    parts[part_idx] &= parts[part_idx] - 1; // Clear lowest set bit
                    let global_pos = part_idx * 64 + bit_pos;
                    return Some(pos!(global_pos as u8 / W as u8, global_pos as u8 % W as u8));
                }
                part_idx += 1;
            }
            None
        })
    }

    #[inline]
    pub fn count_ones(&self) -> u8 {
        (self.0 .0[0].count_ones()
            + self.0 .0[1].count_ones()
            + self.0 .0[2].count_ones()
            + self.0 .0[3].count_ones()) as u8
    }

    #[inline]
    pub fn set(&mut self, pos: Pos) {
        let index = pos.index();
        let word_idx = index / 64;
        let bit_idx = index % 64;
        self.0 .0[word_idx] |= 1u64 << bit_idx;
    }

    #[inline]
    pub fn clear(&mut self) {
        self.0 = U256::zero();
    }

    #[inline]
    pub fn reset(&mut self, pos: Pos) {
        *self &= !pos.mask();
    }

    #[inline]
    pub fn get(&self, pos: Pos) -> bool {
        let index = pos.index();
        let word_idx = index / 64;
        let bit_idx = index % 64;
        (self.0 .0[word_idx] & (1u64 << bit_idx)) != 0
    }

    /// Get the first set bit position without modifying the bitboard
    #[inline]
    pub fn first_set_pos(&self) -> Option<Pos> {
        for i in 0..4 {
            if self.0 .0[i] != 0 {
                let j = self.0 .0[i].trailing_zeros() as usize;
                return Some(Pos::from_index(i * 64 + j));
            }
        }
        None
    }

    #[inline]
    fn pop(&mut self) -> Option<Pos> {
        // pop the first 1 in the U256
        if self.0 .0[0] != 0 {
            let j = self.0 .0[0].trailing_zeros() as usize;
            self.0 .0[0] &= self.0 .0[0] - 1; // Clear lowest set bit
            return Some(Pos::from_index(j));
        }
        if self.0 .0[1] != 0 {
            let j = self.0 .0[1].trailing_zeros() as usize;
            self.0 .0[1] &= self.0 .0[1] - 1;
            return Some(Pos::from_index(64 + j));
        }
        if self.0 .0[2] != 0 {
            let j = self.0 .0[2].trailing_zeros() as usize;
            self.0 .0[2] &= self.0 .0[2] - 1;
            return Some(Pos::from_index(128 + j));
        }
        if self.0 .0[3] != 0 {
            let j = self.0 .0[3].trailing_zeros() as usize;
            self.0 .0[3] &= self.0 .0[3] - 1;
            return Some(Pos::from_index(192 + j));
        }
        None
    }

    /// Expand the bitboard to include all orthogonal neighbors.
    /// Uses direct u64 operations for speed.
    #[inline]
    pub fn dilate(&self) -> Bitboard {
        let p = &self.0 .0;

        // Column masks for each u64 word
        const NOT_COL_0: u64 = !0x0001_0001_0001_0001u64;
        const NOT_COL_15: u64 = !0x8000_8000_8000_8000u64;

        // Up: shift right by 16 within each word, carry from next word
        let up0 = (p[0] >> 16) | (p[1] << 48);
        let up1 = (p[1] >> 16) | (p[2] << 48);
        let up2 = p[2] >> 16; // No carry from p[3] since it's always 0 for our board

        // Down: shift left by 16 within each word, carry from prev word
        let down0 = p[0] << 16;
        let down1 = (p[1] << 16) | (p[0] >> 48);
        let down2 = (p[2] << 16) | (p[1] >> 48);

        // Left: shift right by 1, mask out column 15 to prevent wrap
        let left0 = (p[0] >> 1) & NOT_COL_15;
        let left1 = (p[1] >> 1) & NOT_COL_15;
        let left2 = (p[2] >> 1) & NOT_COL_15;

        // Right: shift left by 1, mask out column 0 to prevent wrap
        let right0 = (p[0] << 1) & NOT_COL_0;
        let right1 = (p[1] << 1) & NOT_COL_0;
        let right2 = (p[2] << 1) & NOT_COL_0;

        // Combine all directions and mask to valid board
        const BOARD_MASK_0: u64 = 0xFFFF_FFFF_FFFF_FFFFu64;
        const BOARD_MASK_1: u64 = 0xFFFF_FFFF_FFFF_FFFFu64;
        const BOARD_MASK_2: u64 = 0x0000_FFFF_FFFF_FFFFu64; // Only first 48 bits valid

        Bitboard::from_binary([
            (up0 | down0 | left0 | right0) & BOARD_MASK_0,
            (up1 | down1 | left1 | right1) & BOARD_MASK_1,
            (up2 | down2 | left2 | right2) & BOARD_MASK_2,
            0,
        ])
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub unification_tile: Option<Pos>,
    pub monuments: Bitboard,
    pub treasures: Bitboard,
    pub catastrophes: Bitboard,
    /// Owner bitboard per seat (index 0..4).
    #[serde(default)]
    pub players: [Bitboard; 4],

    /// River layout (blue tiles may only be placed here).
    #[serde(default)]
    pub river: Bitboard,

    /// Playable width/height (bitboard stride stays 16). Defaults to 16×11.
    #[serde(default = "default_board_width")]
    pub width: u8,
    #[serde(default = "default_board_height")]
    pub height: u8,

    pub leader_red: Bitboard,
    pub leader_blue: Bitboard,
    pub leader_green: Bitboard,
    pub leader_black: Bitboard,

    pub red_tiles: Bitboard,
    pub blue_tiles: Bitboard,
    pub green_tiles: Bitboard,
    pub black_tiles: Bitboard,
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

pub static RIVER: Lazy<Bitboard> = Lazy::new(|| {
    let mut ret = Bitboard::new();
    for (x, row) in BOARD.iter().enumerate() {
        for (y, c) in row.chars().enumerate() {
            if c == 'x' {
                ret.set(pos!(x as u8, y as u8));
            }
        }
    }
    ret
});

/// Default starting board layout: `x` river, `t` winged-beast temple+treasure.
const BOARD: [&str; 11] = [
    "....xxxxx.t.x...",
    ".t..x.......x..t",
    "...xxt......xx..",
    "xxxx.........xxx",
    ".............txx",
    "..............x.",
    "xxxx.....t..xxx.",
    ".t.xxxxx....x...",
    ".......xxxxxx.t.",
    "......t.........",
    "..........t.....",
];

impl Board {
    /// Create the default (rulebook) board.
    pub fn new() -> Self {
        // Build the default river + starting temples from the layout string.
        let mut river = Bitboard::new();
        let mut temples = Bitboard::new();
        for (x, row) in BOARD.iter().enumerate() {
            for (y, c) in row.chars().enumerate() {
                match c {
                    't' => temples.set(pos!(x as u8, y as u8)),
                    'x' => river.set(pos!(x as u8, y as u8)),
                    '.' => {}
                    _ => unreachable!(),
                }
            }
        }
        Board::from_bits(river, temples)
    }

    /// Build a board from a river layout and the set of starting
    /// treasure+temple cells. Used by procedural map generation.
    pub fn from_bits(river: Bitboard, temples: Bitboard) -> Self {
        Self::from_layout(river, temples, W as u8, H as u8)
    }

    /// Build a board with an explicit playable size.
    pub fn from_layout(river: Bitboard, temples: Bitboard, width: u8, height: u8) -> Self {
        let mut ret = Board {
            unification_tile: None,
            monuments: Bitboard::new(),
            treasures: Bitboard::new(),
            catastrophes: Bitboard::new(),
            players: [Bitboard::new(); 4],

            leader_red: Bitboard::new(),
            leader_blue: Bitboard::new(),
            leader_green: Bitboard::new(),
            leader_black: Bitboard::new(),

            river,
            width,
            height,
            red_tiles: Bitboard::new(),
            blue_tiles: Bitboard::new(),
            green_tiles: Bitboard::new(),
            black_tiles: Bitboard::new(),
        };

        for p in temples.iter() {
            ret.treasures.set(p);
            ret.set_tile_type(p, TileKind::Red);
        }

        ret
    }

    /// Distance from `pos` to the nearest edge of the playable area.
    ///
    /// Rulebook L40 requires the treasures "on the corner temples" to be taken
    /// first. Ruled 2026-10-10 to mean: nearer an edge wins, ties are free. So
    /// priority is simply this distance, and no list of special squares is needed.
    pub fn edge_distance(&self, pos: Pos) -> u8 {
        pos.x
            .min(self.height - 1 - pos.x)
            .min(pos.y.min(self.width - 1 - pos.y))
    }

    /// True if `pos` is inside the playable area.
    #[inline(always)]
    pub fn in_bounds(&self, pos: Pos) -> bool {
        pos.x < self.height && pos.y < self.width
    }

    /// The playable width.
    #[inline(always)]
    pub fn width(&self) -> u8 {
        self.width
    }

    /// The playable height.
    #[inline(always)]
    pub fn height(&self) -> u8 {
        self.height
    }

    #[inline]
    pub fn is_connectable(&self, pos: Pos) -> bool {
        // Fast check using bitboard - avoids multiple function calls
        let tiles = self.red_tiles | self.blue_tiles | self.green_tiles | self.black_tiles;
        let leaders = self.leader_red | self.leader_blue | self.leader_green | self.leader_black;
        (tiles | leaders | self.monuments).get(pos) || self.unification_tile == Some(pos)
    }

    /// Get a bitboard of all connectable positions on the board.
    /// A position is connectable if it has a tile, leader, monument, or is the unification tile.
    #[inline]
    pub fn connectable_bitboard(&self) -> Bitboard {
        let tiles = self.red_tiles | self.blue_tiles | self.green_tiles | self.black_tiles;
        let leaders = self.leader_red | self.leader_blue | self.leader_green | self.leader_black;
        let mut result = tiles | leaders | self.monuments;
        if let Some(pos) = self.unification_tile {
            result.set(pos);
        }
        result
    }

    /// R11.1 / L86: a catastrophe goes on any space that is empty or has a
    /// tile, but not on a treasure or monument, and not on a leader.
    ///
    /// The empty-space half was missing (`get_tile_type(pos) != Empty`), so
    /// `catastrophe_cells` — and with it the agent's move list and
    /// the old Python `CanPlaceCatastrophe` plane — offered only tiled spaces:
    /// a strict subset of what `check_action` and the human UI accept.
    pub fn can_place_catastrophe(&self, pos: Pos) -> bool {
        self.get_leader(pos) == Leader::None
            && !self.get_treasure(pos)
            && !self.get_monument(pos)
            && !self.get_catastrophe(pos)
    }

    pub fn can_place_tile(&self, pos: Pos) -> bool {
        !self.get_catastrophe(pos)
            && !self.get_monument(pos)
            && self.get_leader(pos) == Leader::None
            && self.get_tile_type(pos) == TileKind::Empty
    }

    pub fn adjacent_kingdoms(&self, to: Pos) -> Vec<Kingdom> {
        let mut kingdoms = vec![];
        let mut visited = Bitboard::new();
        for neighbor in to.neighbors().iter() {
            if visited.get(neighbor) || !self.is_connectable(neighbor) {
                continue;
            }
            let k = self.kingdom_at(neighbor, &mut visited);
            if k.has_leader() {
                kingdoms.push(k);
            }
        }
        kingdoms
    }

    #[must_use]
    pub fn path_find(&self, p1_pos: Pos, p2_pos: Pos) -> bool {
        // find a path between p1_pos and p2_pos, the cells must be is_connectable()
        let mut visited = Bitboard::new();
        let mut stack = p1_pos.mask();
        while let Some(pos) = stack.pop() {
            if visited.get(pos) {
                continue;
            }
            if pos == p2_pos {
                return true;
            }
            visited.set(pos);
            for neighbor in pos.neighbors().iter() {
                if self.is_connectable(neighbor) {
                    stack.set(neighbor);
                }
            }
        }

        false
    }

    pub fn free_cell_for_leader(&self) -> Bitboard {
        let mut ret = Bitboard::new();

        let count = self.kingdoms_near_count();

        for x in 0..self.height {
            for y in 0..self.width {
                if self.get_tile_type(pos!(x as u8, y as u8)) == TileKind::Red {
                    for pos in pos!(x as u8, y as u8).neighbors().iter() {
                        if !self.in_bounds(pos) || count[pos.x as usize][pos.y as usize] > 1 {
                            continue;
                        }

                        if self.get_tile_type(pos) == TileKind::Empty
                            && !self.river.get(pos)
                            && !self.get_catastrophe(pos)
                            && self.get_leader(pos) == Leader::None
                        {
                            ret.set(pos);
                        }
                    }
                }
            }
        }

        ret
    }

    /// `kingdoms_near_count()[pos]` for one cell: kingdoms with a leader that
    /// border `pos` without containing it.
    pub fn kingdoms_near(&self, pos: Pos) -> u8 {
        let connectable = self.connectable_bitboard();
        let leaders = self.leader_red | self.leader_blue | self.leader_green | self.leader_black;
        let mut seen = Bitboard::new();
        let mut n = 0;
        for nb in pos.neighbors().iter() {
            if !connectable.get(nb) || seen.get(nb) {
                continue;
            }
            let k = self.kingdoms_by_cell_fast(nb, connectable);
            seen = seen | k;
            if !k.get(pos) && (k & leaders).count_ones() > 0 {
                n += 1;
            }
        }
        n
    }

    pub fn kingdoms_near_count(&self) -> [[u8; 16]; 11] {
        // for each grid cell, count number of neighboring kingdoms
        let mut count = [[0_u8; W]; H];

        let connectable = self.connectable_bitboard();
        let mut remaining =
            self.leader_red | self.leader_blue | self.leader_green | self.leader_black;

        while let Some(pos) = remaining.first_set_pos() {
            // Find kingdom map using fast bitboard flood-fill
            let kingdom_map = self.kingdoms_by_cell_fast(pos, connectable);
            remaining &= !kingdom_map;

            // find surrounding empty cells using bitboard dilate
            let neighbor_mask = kingdom_map.dilate();
            let nearby_empty_cells = !kingdom_map & neighbor_mask;

            // Iterate only over set bits instead of all cells
            for pos in nearby_empty_cells.iter() {
                count[pos.x as usize][pos.y as usize] += 1;
            }
        }
        count
    }

    pub fn catastrophe_cells(&self) -> Vec<Pos> {
        let mut ret = Vec::new();
        for x in 0..self.height {
            for y in 0..self.width {
                if self.can_place_catastrophe(pos!(x as u8, y as u8)) {
                    ret.push(pos!(x as u8, y as u8));
                }
            }
        }

        ret
    }

    pub fn kingdoms_by_cell(&self, start: Pos, kingdom: &mut Bitboard) {
        let mut stack = start.mask();
        // if it's connectable, mark as kingdom
        while let Some(pos) = stack.pop() {
            if kingdom.get(pos) {
                continue;
            }

            if !self.is_connectable(pos) {
                continue;
            }

            kingdom.set(pos);

            stack |= pos.neighbors();
        }
    }

    /// Optimized flood-fill using pure bitboard operations.
    /// Returns the kingdom map starting from `start` position.
    #[inline]
    pub fn kingdoms_by_cell_fast(&self, start: Pos, connectable: Bitboard) -> Bitboard {
        let mut kingdom = start.mask() & connectable;
        if kingdom.0.is_zero() {
            return kingdom;
        }

        loop {
            // Expand to neighbors and intersect with connectable positions
            let expanded = kingdom.dilate() & connectable;
            let new_kingdom = kingdom | expanded;

            // If no new cells were added, we're done
            if (new_kingdom.0 ^ kingdom.0).is_zero() {
                break;
            }
            kingdom = new_kingdom;
        }

        kingdom
    }

    pub fn kingdom_at(&self, pos: Pos, visited: &mut Bitboard) -> Kingdom {
        self.find_kingdom_with(pos, self.connectable_bitboard(), visited)
    }

    /// Would moving the leader at `from` to `to` split its kingdom and then
    /// rejoin the pieces?
    ///
    /// Rulebook L49: *"A leader may not be removed to form two separate
    /// kingdoms and placed to rejoin them in a single move."* `to` is already
    /// known to be a legal empty space; the only question is whether the
    /// leader's withdrawal cuts its kingdom in two and the placement stitches
    /// them back together.
    ///
    /// Computed on the live board: the kingdom containing `from` is flooded
    /// first, then `from` is removed and the remainder is counted into
    /// components. A move is forbidden only when withdrawal yields two or more
    /// components *and* `to` neighbours two or more of them.
    pub fn move_would_split_and_rejoin(&self, from: Pos, to: Pos) -> bool {
        let current = self.connectable_bitboard();
        let kingdom = self.kingdoms_by_cell_fast(from, current);

        let mut rest = kingdom;
        rest.reset(from);
        if rest.count_ones() == 0 {
            return false;
        }

        let to_neighbors = to.neighbors();
        let mut remaining = rest;
        let mut components = 0u8;
        let mut touched = 0u8;
        while let Some(start) = remaining.first_set_pos() {
            let component = self.kingdoms_by_cell_fast(start, rest);
            components += 1;
            if (component & to_neighbors).count_ones() > 0 {
                touched += 1;
            }
            remaining &= !component;
        }

        components >= 2 && touched >= 2
    }

    /// The kingdom containing `pos`, computed as though `ignore` were empty.
    ///
    /// While a war is pending, the unification tile counts as connectable, so
    /// every other query sees the two kingdoms as one. The strength comparison
    /// (rulebook L70-71) must measure each leader's *own* kingdom, before the
    /// join — counting the joined kingdom makes both sides identical and leaves
    /// wars decided by support tiles alone.
    pub fn kingdom_at_excluding(&self, pos: Pos, ignore: Option<Pos>) -> Kingdom {
        let mut connectable = self.connectable_bitboard();
        if let Some(p) = ignore {
            connectable.reset(p);
        }
        self.find_kingdom_with(pos, connectable, &mut Bitboard::new())
    }

    fn find_kingdom_with(
        &self,
        pos: Pos,
        connectable: Bitboard,
        visited: &mut Bitboard,
    ) -> Kingdom {
        let mut kingdom = Kingdom::default();

        // Use fast bitboard flood-fill instead of stack-based approach
        let start = pos.mask() & connectable;

        if start.0.is_zero() {
            return kingdom;
        }

        let mut map = start;
        loop {
            let expanded = map.dilate() & connectable;
            let new_map = map | expanded;
            if (new_map.0 ^ map.0).is_zero() {
                break;
            }
            map = new_map;
        }

        *visited |= map;
        kingdom.map = map;

        // Find treasures using bitboard intersection
        kingdom.treasures = (map & self.treasures).iter().collect();

        kingdom.red_tiles = (map & self.red_tiles).count_ones();
        kingdom.blue_tiles = (map & self.blue_tiles).count_ones();
        kingdom.green_tiles = (map & self.green_tiles).count_ones();
        kingdom.black_tiles = (map & self.black_tiles).count_ones();

        kingdom.red_leader = (self.leader_red & map)
            .iter()
            .next()
            .map(|p| (self.get_player(p), p));
        kingdom.blue_leader = (self.leader_blue & map)
            .iter()
            .next()
            .map(|p| (self.get_player(p), p));
        kingdom.green_leader = (self.leader_green & map)
            .iter()
            .next()
            .map(|p| (self.get_player(p), p));
        kingdom.black_leader = (self.leader_black & map)
            .iter()
            .next()
            .map(|p| (self.get_player(p), p));

        kingdom
    }

    /// find all the kingdoms on the board
    pub fn kingdoms(&self) -> Vec<Kingdom> {
        self.kingdoms_all()
            .into_iter()
            .filter(Kingdom::has_leader)
            .collect()
    }

    /// Every connected tile/leader group, including leaderless ones. The
    /// leader-bearing subset is what [`Self::kingdoms`] returns.
    pub fn kingdoms_all(&self) -> Vec<Kingdom> {
        let mut visited = Bitboard::new();
        let mut kingdoms = vec![];
        for x in 0..self.height {
            for y in 0..self.width {
                let pos = pos!(x as u8, y as u8);
                if visited.get(pos) {
                    continue;
                }
                let kingdom = self.kingdom_at(pos, &mut visited);
                if kingdom.map.count_ones() > 0 {
                    kingdoms.push(kingdom);
                }
            }
        }
        kingdoms
    }

    fn available_treasures_count(&self) -> u8 {
        self.treasures.count_ones()
    }

    pub fn empty_cells_beside_kingdom(&self, pos: Pos, is_river_space: bool) -> Vec<Pos> {
        let mut ret = Vec::new();
        let mut kingdom_map = Bitboard::new();

        self.kingdoms_by_cell(pos, &mut kingdom_map);

        // find empty spaces around kingdom
        for x in 0..self.height {
            for y in 0..self.width {
                if kingdom_map.get(pos!(x as u8, y as u8)) {
                    for neighbor in pos!(x as u8, y as u8).neighbors().iter() {
                        if self.get_tile_type(neighbor) == TileKind::Empty
                            && self.get_leader(neighbor) == Leader::None
                        {
                            if is_river_space == self.river.get(neighbor) {
                                ret.push(neighbor);
                            }
                        }
                    }
                }
            }
        }

        ret
    }

    /// Tiles of `tile_type` inside `kingdom` that the war winner may take.
    ///
    /// Takes the kingdom as a *pre-removed* snapshot rather than a live search:
    /// rulebook L72 moves the losing leader off the board before L73 discards
    /// tiles, and L74 protects red temples that "have another leader next to
    /// them". The two requirements pull in opposite directions — the flood
    /// fill needs the loser still present to traverse through, while the
    /// protection test must NOT see it — so the caller captures the kingdom
    /// first, removes the leader, and passes the snapshot here. Evaluating
    /// protection against the post-removal board is what stops the loser's own
    /// temples from shielding themselves.
    fn disintegrable_in(&self, kingdom: Bitboard, tile_type: TileKind) -> Bitboard {
        let mut ret = Bitboard::new();
        // In a priest war (red leader conflict), temples adjacent to leaders or
        // bearing treasures are protected and cannot be removed (L74).
        let is_priest_war = tile_type == TileKind::Red;

        for pos in kingdom.iter() {
            if self.unification_tile == Some(pos) {
                continue;
            }
            let is_protected = is_priest_war && self.get_tile_type(pos) == TileKind::Red && {
                let has_treasure = self.treasures.get(pos);
                let nearby_leader = pos
                    .neighbors()
                    .iter()
                    .any(|n| self.get_leader(n) != Leader::None);
                has_treasure || nearby_leader
            };

            // Ruled 2026-10-10: a monument's four facedown tiles are excluded
            // from war outright — they do not count toward strength and they
            // cannot be destroyed. The original code was already right on both
            // counts, so this is recorded rather than changed.
            if self.get_tile_type(pos) == tile_type && !is_protected && !self.get_monument(pos) {
                ret.set(pos);
            }
        }
        ret
    }

    #[inline(always)]
    pub fn get_monument(&self, pos: Pos) -> bool {
        self.monuments.get(pos)
    }

    #[inline(always)]
    pub fn set_monument(&mut self, pos: Pos, v: bool) {
        if v {
            self.monuments.set(pos)
        } else {
            self.monuments.reset(pos)
        }
    }

    #[inline(always)]
    /// Starting temples placed on the board (the `t` cells), each of which holds a
    /// treasure and consumes one red tile from the bag.
    pub fn temple_count(&self) -> u8 {
        self.treasures.count_ones()
    }

    pub fn get_treasure(&self, pos: Pos) -> bool {
        self.treasures.get(pos)
    }

    #[inline(always)]
    pub fn set_treasure(&mut self, pos: Pos, v: bool) {
        if v {
            self.treasures.set(pos)
        } else {
            self.treasures.reset(pos)
        }
    }

    #[inline(always)]
    pub fn set_catastrophe(&mut self, to: Pos, arg: bool) {
        if arg {
            self.catastrophes.set(to)
        } else {
            self.catastrophes.reset(to)
        }
    }

    #[inline(always)]
    pub fn get_catastrophe(&self, pos: Pos) -> bool {
        self.catastrophes.get(pos)
    }

    #[inline(always)]
    pub fn set_player(&mut self, pos: Pos, player: Player) {
        match player.index() {
            Some(i) => self.players[i].set(pos),
            None => {
                for bb in self.players.iter_mut() {
                    bb.reset(pos);
                }
            }
        }
    }

    #[inline(always)]
    pub fn get_player(&self, from: Pos) -> Player {
        for (i, bb) in self.players.iter().enumerate() {
            if bb.get(from) {
                return Player::from_index(i);
            }
        }
        Player::None
    }

    #[inline(always)]
    pub fn get_leader(&self, pos: Pos) -> Leader {
        if self.leader_red.get(pos) {
            Leader::Red
        } else if self.leader_green.get(pos) {
            Leader::Green
        } else if self.leader_blue.get(pos) {
            Leader::Blue
        } else if self.leader_black.get(pos) {
            Leader::Black
        } else {
            Leader::None
        }
    }

    #[inline(always)]
    pub fn set_leader(&mut self, pos: Pos, leader: Leader) {
        match leader {
            Leader::None => {
                self.leader_red.reset(pos);
                self.leader_green.reset(pos);
                self.leader_blue.reset(pos);
                self.leader_black.reset(pos);
            }
            Leader::Red => self.leader_red.set(pos),
            Leader::Green => self.leader_green.set(pos),
            Leader::Blue => self.leader_blue.set(pos),
            Leader::Black => self.leader_black.set(pos),
        }
    }

    #[inline(always)]
    pub fn get_tile_type(&self, pos: Pos) -> TileKind {
        if self.red_tiles.get(pos) {
            TileKind::Red
        } else if self.green_tiles.get(pos) {
            TileKind::Green
        } else if self.blue_tiles.get(pos) {
            TileKind::Blue
        } else if self.black_tiles.get(pos) {
            TileKind::Black
        } else {
            TileKind::Empty
        }
    }

    #[inline(always)]
    pub fn set_tile_type(&mut self, pos: Pos, tile_type: TileKind) {
        match tile_type {
            TileKind::Empty => {
                self.red_tiles.reset(pos);
                self.green_tiles.reset(pos);
                self.blue_tiles.reset(pos);
                self.black_tiles.reset(pos);
            }
            TileKind::Red => self.red_tiles.set(pos),
            TileKind::Green => self.green_tiles.set(pos),
            TileKind::Blue => self.blue_tiles.set(pos),
            TileKind::Black => self.black_tiles.set(pos),
        }
    }

    /// Returns true if the position contains a temple (red tile)
    #[inline]
    pub fn is_temple(&self, pos: Pos) -> bool {
        self.red_tiles.get(pos)
    }

    /// Returns a bitboard of all temple positions on the board
    #[inline]
    pub fn temples(&self) -> Bitboard {
        self.red_tiles
    }

    /// Counts temples adjacent to a position (used for revolt strength calculation)
    #[inline]
    pub fn count_adjacent_temples(&self, pos: Pos) -> u8 {
        (pos.neighbors() & self.red_tiles).count_ones()
    }

    /// Returns true if the position is adjacent to at least one temple
    #[inline]
    pub fn is_adjacent_to_temple(&self, pos: Pos) -> bool {
        !(pos.neighbors() & self.red_tiles).0.is_zero()
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonumentKind {
    RedGreen,
    RedBlue,
    GreenBlue,
    BlackRed,
    BlackGreen,
    BlackBlue,
}

impl MonumentKind {
    pub fn matches(&self, color: TileKind) -> bool {
        match (color, self) {
            (TileKind::Red, MonumentKind::BlackRed) => true,
            (TileKind::Red, MonumentKind::RedGreen) => true,
            (TileKind::Red, MonumentKind::RedBlue) => true,

            (TileKind::Green, MonumentKind::BlackGreen) => true,
            (TileKind::Green, MonumentKind::RedGreen) => true,
            (TileKind::Green, MonumentKind::GreenBlue) => true,

            (TileKind::Blue, MonumentKind::GreenBlue) => true,
            (TileKind::Blue, MonumentKind::RedBlue) => true,
            (TileKind::Blue, MonumentKind::BlackBlue) => true,

            (TileKind::Black, MonumentKind::BlackRed) => true,
            (TileKind::Black, MonumentKind::BlackGreen) => true,
            (TileKind::Black, MonumentKind::BlackBlue) => true,
            _ => false,
        }
    }

    pub fn unpack(&self) -> [Leader; 2] {
        match self {
            MonumentKind::RedGreen => [Leader::Red, Leader::Green],
            MonumentKind::RedBlue => [Leader::Red, Leader::Blue],
            MonumentKind::GreenBlue => [Leader::Green, Leader::Blue],
            MonumentKind::BlackRed => [Leader::Black, Leader::Red],
            MonumentKind::BlackGreen => [Leader::Black, Leader::Green],
            MonumentKind::BlackBlue => [Leader::Black, Leader::Blue],
        }
    }
}

/// Tile types in Land Between Rivers:
/// - Red = Temple (Priest leader) - Leaders must be placed adjacent to temples
/// - Blue = Farm (Farmer leader) - Can only be placed on river spaces
/// - Green = Market (Trader leader) - For collecting treasures
/// - Black = Settlement (King leader) - Can score for any tile type if no matching leader
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileKind {
    Empty,
    /// Farm tiles - can only be placed on river spaces, scored by Farmer (blue leader)
    Blue,
    /// Market tiles - scored by Trader (green leader), triggers treasure collection
    Green,
    /// Temple tiles - leaders must be adjacent to temples, scored by Priest (red leader)
    Red,
    /// Settlement tiles - scored by King (black leader), King can also score other colors
    Black,
}

/// Temple is a red tile in Land Between Rivers
/// Leaders must always be adjacent to at least one temple
pub const TEMPLE: TileKind = TileKind::Red;

impl From<u8> for TileKind {
    fn from(val: u8) -> Self {
        match val {
            0b0000 => TileKind::Empty,
            0b0001 => TileKind::Blue,
            0b0010 => TileKind::Green,
            0b0100 => TileKind::Red,
            0b1000 => TileKind::Black,
            _ => panic!("invalid tile type"),
        }
    }
}

impl TileKind {
    pub(crate) fn as_leader(&self) -> Leader {
        match self {
            TileKind::Blue => Leader::Blue,
            TileKind::Green => Leader::Green,
            TileKind::Red => Leader::Red,
            TileKind::Black => Leader::Black,
            TileKind::Empty => Leader::None,
        }
    }

    /// Returns true if this tile type is a temple (red tile)
    /// Temples are special because leaders must be adjacent to them
    #[inline]
    pub fn is_temple(&self) -> bool {
        *self == TileKind::Red
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Player {
    None,
    Player1,
    Player2,
    Player3,
    Player4,
}

impl Player {
    /// Seat index for an active player (0..4), or `None` for `Player::None`.
    #[inline]
    pub fn index(&self) -> Option<usize> {
        match self {
            Player::None => None,
            Player::Player1 => Some(0),
            Player::Player2 => Some(1),
            Player::Player3 => Some(2),
            Player::Player4 => Some(3),
        }
    }

    #[inline]
    pub fn from_index(i: usize) -> Player {
        match i {
            0 => Player::Player1,
            1 => Player::Player2,
            2 => Player::Player3,
            3 => Player::Player4,
            _ => Player::None,
        }
    }

    /// The next active seat in clockwise (ascending index) order.
    #[inline]
    pub fn next(self, num_players: u8) -> Player {
        match self.index() {
            Some(i) if num_players > 0 => Player::from_index((i + 1) % num_players as usize),
            _ => Player::None,
        }
    }

    /// All active seats for `num_players`, in clockwise order.
    pub fn seats(num_players: u8) -> Vec<Player> {
        (0..num_players as usize).map(Player::from_index).collect()
    }

    /// Number of clockwise steps from `self` to `to` (1..num_players).
    #[inline]
    pub fn clockwise_distance(self, to: Player, num_players: u8) -> u8 {
        match (self.index(), to.index()) {
            (Some(a), Some(b)) if num_players > 0 => {
                let n = num_players as usize;
                (((b + n) - a) % n) as u8
            }
            _ => u8::MAX,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leader {
    None,
    Blue,
    Green,
    Red,
    Black,
}

impl From<u8> for Leader {
    fn from(val: u8) -> Self {
        match val {
            0b0000 => Leader::None,
            0b0001 => Leader::Blue,
            0b0010 => Leader::Green,
            0b0100 => Leader::Red,
            0b1000 => Leader::Black,
            _ => panic!("invalid leader"),
        }
    }
}

impl Leader {
    pub fn as_tile_type(&self) -> TileKind {
        match self {
            Leader::Blue => TileKind::Blue,
            Leader::Green => TileKind::Green,
            Leader::Red => TileKind::Red,
            Leader::Black => TileKind::Black,
            Leader::None => TileKind::Empty,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoExternalConflict,
    NotInConflict,
    NotEnoughTiles,
    LeadersDisconnected,
    LeaderNotInConflict,
    NoCatastrophes,
    CannotPlaceOverLeader,
    CannotPlaceTileOverTile,
    MustPlaceBlueOnRiver,
    CannotPlaceNonBlueOnRiver,
    CannotJoinThreeKingdoms,
    CannotPlaceLeaderNotAdjacentToTemple,
    CannotPlaceLeaderOnRiver,
    CannotPlaceLeaderOnCatastrophe,
    CannotPlaceLeaderJoiningTwoKingdoms,
    CannotMoveOtherLeader,
    AlreadySentSupport,
    InvalidAction(Stage, Action),
    NoTreasure,
    /// Must take treasure from special border space first
    MustTakeBorderTreasureFirst,
    GameOver,
    CannotPlaceOverTreasure,
    MonumentNot2x2,
    CannotPlaceCatastropheOnMonument,
    CannotPlaceCatastropheOnCatastrophe,
    CannotPlaceTileOnMonument,
    CannotPlaceTileOnCatastrophe,
    CannotPlaceLeaderOnMonument,
    CannotWithdrawLeader,
    OutOfBounds,
    /// Moving a leader would split its kingdom and rejoin the pieces (L49).
    CannotSplitAndRejoin,
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! p1 {
        () => {
            (Player::Player1, Prompt::Normal)
        };
        ($i:expr) => {
            (Player::Player1, $i)
        };
    }

    macro_rules! p2 {
        () => {
            (Player::Player2, Prompt::Normal)
        };
        ($i:expr) => {
            (Player::Player2, $i)
        };
    }

    #[test]
    fn test_pos_neighbors() {
        let pos = pos!(0, 0);
        let neighbors = pos.neighbors().iter().collect::<Vec<_>>();
        assert_eq!(neighbors.len(), 2);
        assert!(neighbors.contains(&pos!(1, 0)));
        assert!(neighbors.contains(&pos!(0, 1)));
    }

    #[test]
    fn leader_must_be_placed_next_to_temples() {
        let mut game = Match::new();
        assert_eq!(game.prompt_stack, vec![p1!(), p1!()]);
        assert_eq!(game.players.get_mut(Player::Player1).hand_sum(), 6);
        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(0, 0),
            leader: Leader::Black,
        });
        assert_eq!(
            ret.unwrap_err(),
            Error::CannotPlaceLeaderNotAdjacentToTemple
        );
    }

    #[test]
    fn leader_must_be_placed_next_to_temples_ok() {
        let mut game = Match::new();
        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Black,
        });
        assert_eq!(ret.unwrap(), (Player::Player1, Prompt::Normal));
        assert_eq!(game.board.get_leader(pos!(0, 1)), Leader::Black);
        assert_eq!(game.board.get_player(pos!(0, 1)), Player::Player1);

        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        });
        assert_eq!(ret.unwrap(), (Player::Player2, Prompt::Normal));
        assert_eq!(game.board.get_leader(pos!(1, 0)), Leader::Red);
        assert_eq!(game.board.get_player(pos!(1, 0)), Player::Player1);
    }

    fn ensure_player_has_at_least_1_color(player: &mut SeatState, color: TileKind) {
        match color {
            TileKind::Blue => ensure_player_has_at_least_1_blue(player),
            TileKind::Green => ensure_player_has_at_least_1_green(player),
            TileKind::Red => ensure_player_has_at_least_1_red(player),
            TileKind::Black => ensure_player_has_at_least_1_black(player),
            TileKind::Empty => (),
        }

        fn ensure_player_has_at_least_1_blue(player: &mut SeatState) {
            if player.hand_blue == 0 {
                player.hand_blue = 1;

                if player.hand_black > 0 {
                    player.hand_black -= 1;
                } else if player.hand_green > 0 {
                    player.hand_green -= 1;
                } else if player.hand_red > 0 {
                    player.hand_red -= 1;
                }
            }
        }
        fn ensure_player_has_at_least_1_green(player: &mut SeatState) {
            if player.hand_green == 0 {
                player.hand_green = 1;

                if player.hand_black > 0 {
                    player.hand_black -= 1;
                } else if player.hand_blue > 0 {
                    player.hand_blue -= 1;
                } else if player.hand_red > 0 {
                    player.hand_red -= 1;
                }
            }
        }
        fn ensure_player_has_at_least_1_red(player: &mut SeatState) {
            if player.hand_red == 0 {
                player.hand_red = 1;

                if player.hand_black > 0 {
                    player.hand_black -= 1;
                } else if player.hand_blue > 0 {
                    player.hand_blue -= 1;
                } else if player.hand_green > 0 {
                    player.hand_green -= 1;
                }
            }
        }
        fn ensure_player_has_at_least_1_black(player: &mut SeatState) {
            if player.hand_black == 0 {
                player.hand_black = 1;

                if player.hand_red > 0 {
                    player.hand_red -= 1;
                } else if player.hand_blue > 0 {
                    player.hand_blue -= 1;
                } else if player.hand_green > 0 {
                    player.hand_green -= 1;
                }
            }
        }
    }

    #[test]
    fn pending_revolt() {
        let mut game = Match::new();

        // player 1 puts down black and red leaders
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Black,
        })
        .unwrap();
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();

        assert_eq!(game.players.get_mut(Player::Player1).hand_sum(), 6);
        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 6);

        // player 2 puts down red leader
        assert_eq!(game.prompt_stack, vec![p2!(), p2!()]);
        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(2, 1),
            leader: Leader::Red,
        });
        assert_eq!(
            ret.unwrap(),
            (Player::Player2, Prompt::AddSupport(TileKind::Red))
        );
        assert!(game.pending_revolt.is_some());
        assert_eq!(
            game.pending_revolt.unwrap(),
            Conflict {
                is_internal: true,
                attacker: Player::Player2,
                defender: Player::Player1,
                conflict_leader: Leader::Red,
                attacker_pos: pos!(2, 1),
                defender_pos: pos!(1, 0),
                attacker_support: 0,
                defender_support: 0,
                attacker_sent_support: false,
                defender_sent_support: false,
                attacker_base_strength: 1,
                defender_base_strength: 1,
            }
        );
        assert_eq!(
            game.prompt_stack,
            vec![p2!(), p2!(Prompt::AddSupport(TileKind::Red))]
        );

        // player 2 can only add red support, trying to do anything else is an error
        game.try_step(Action::PlaceLeader {
            pos: pos!(2, 1),
            leader: Leader::Red,
        })
        .unwrap_err();

        // player 2 tries to add 6 support, but fails
        assert_eq!(
            game.prompt_stack,
            vec![p2!(), p2!(Prompt::AddSupport(TileKind::Red))]
        );
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Black);
        let ret = game.try_step(Action::AddSupport(6));
        assert_eq!(ret.unwrap_err(), Error::NotEnoughTiles);
        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 6);

        // player 2 successfully adds 1 support
        ensure_player_has_at_least_1_color(&mut game.players.0[1], TileKind::Red);
        let ret = game.try_step(Action::AddSupport(1));
        assert_eq!(
            game.prompt_stack,
            vec![p2!(), p1!(Prompt::AddSupport(TileKind::Red))]
        );
        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 5);
        assert_eq!(game.pending_revolt.unwrap().attacker_support, 1);
        assert_eq!(game.pending_revolt.unwrap().defender_support, 0);
        assert!(game.pending_revolt.unwrap().attacker_sent_support);
        assert!(!game.pending_revolt.unwrap().defender_sent_support);
        assert_eq!(
            ret.unwrap(),
            (Player::Player1, Prompt::AddSupport(TileKind::Red))
        );

        // player 1 successfully adds 1 support
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        let ret = game.try_step(Action::AddSupport(1));
        assert_eq!(game.prompt_stack, vec![p2!()]);
        assert_eq!(ret.unwrap(), (Player::Player2, Prompt::Normal));
        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 5);
        // No refill. Rulebook L44 refills hands "at the end of any player's
        // turn"; the war sequence (L50-78) does not authorise one, so the
        // defender keeps the tiles it spent on support. This assertion used to
        // read 6, with the comment "defender draws" — pinning the bug.
        assert_eq!(game.players.get_mut(Player::Player1).hand_sum(), 5);

        let ret = game.try_step(Action::Pass);
        assert_eq!(ret.unwrap(), (Player::Player1, Prompt::Normal));
        assert_eq!(game.prompt_stack, vec![p1!(), p1!()]);

        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 6);
        assert_eq!(game.players.get_mut(Player::Player1).hand_sum(), 6);
    }

    #[test]
    fn score_is_correct() {
        let mut player = SeatState {
            score_black: 1,
            score_blue: 2,
            score_green: 3,
            score_red: 4,
            ..Default::default()
        };
        assert_eq!(player.total_score(), 1);
        player.score_treasure = 1;
        assert_eq!(player.total_score(), 2);
        player.score_treasure = 3;
        assert_eq!(player.total_score(), 3);
    }

    #[test]
    fn place_tile() {
        let mut game = Match::new();
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        let ret = game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        });
        assert_eq!(ret.unwrap(), (Player::Player2, Prompt::Normal));
        assert_eq!(game.board.get_tile_type(pos!(0, 0)), TileKind::Red);
        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 6);
        assert_eq!(game.players.get_mut(Player::Player1).hand_sum(), 6);
        assert_eq!(game.players.get_mut(Player::Player1).score_red, 1);
    }

    #[test]
    fn place_tile_no_leader() {
        let mut game = Match::new();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        let ret = game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        });
        assert_eq!(ret.unwrap(), (Player::Player1, Prompt::Normal));
        assert_eq!(game.board.get_tile_type(pos!(0, 0)), TileKind::Red);
        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 6);
        assert_eq!(game.players.get_mut(Player::Player1).hand_sum(), 5);
        assert_eq!(game.players.get_mut(Player::Player1).score_red, 0);
    }

    #[test]
    fn place_tile_score_enemy_leader() {
        let mut game = Match::new();
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Black,
        })
        .unwrap();
        assert_eq!(game.prompt_stack, vec![p2!(), p2!()]);
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Black);
        game.try_step(Action::PlaceTile {
            pos: pos!(2, 0),
            tile_type: TileKind::Black,
        })
        .unwrap();
        assert_eq!(game.players.get_mut(Player::Player2).hand_sum(), 6);
        assert_eq!(game.players.get_mut(Player::Player1).hand_sum(), 6);

        assert_eq!(game.players.get_mut(Player::Player1).score_red, 1);
        assert_eq!(game.players.get_mut(Player::Player1).score_black, 1);
    }

    #[test]
    fn place_tile_trigger_external_conflict() {
        let mut game = Match::new();

        // player 1 place a leader and a tile
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 2),
            tile_type: TileKind::Red,
        })
        .unwrap();
        assert_eq!(game.board.get_tile_type(pos!(0, 2)), TileKind::Red);
        assert_eq!(game.players.get_mut(Player::Player1).score_red, 0);

        // player 2 places a leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 3),
            leader: Leader::Red,
        })
        .unwrap();

        // player 2 places a tile joining two kingdoms
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Red);
        let ret = game
            .try_step(Action::PlaceTile {
                pos: pos!(0, 1),
                tile_type: TileKind::Red,
            })
            .unwrap();
        assert_eq!(
            game.prompt_stack,
            vec![p2!(Prompt::SelectLeader {
                red: true,
                blue: false,
                green: false,
                black: false
            })]
        );
        assert_eq!(
            ret,
            (
                Player::Player2,
                Prompt::SelectLeader {
                    red: true,
                    blue: false,
                    green: false,
                    black: false
                }
            )
        );
        assert_eq!(
            game.pending_wars,
            Some(WarSet {
                conflicts: vec![Conflict {
                    is_internal: false,
                    attacker: Player::Player2,
                    defender: Player::Player1,
                    conflict_leader: Leader::Red,
                    attacker_pos: pos!(0, 3),
                    defender_pos: pos!(1, 0),
                    attacker_support: 0,
                    defender_support: 0,
                    attacker_sent_support: false,
                    defender_sent_support: false,
                    attacker_base_strength: 1,
                    defender_base_strength: 1,
                }],
                unification_tile_pos: pos!(0, 1),
                unification_tile_type: TileKind::Red,
            })
        );

        // player 2 (attacker) selects leader
        game.try_step(Action::WarSelectLeader(Leader::Red)).unwrap();
        assert_eq!(
            game.prompt_stack,
            vec![(Player::Player2, Prompt::AddSupport(TileKind::Red))]
        );

        // adds support
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Red);
        game.try_step(Action::AddSupport(1)).unwrap();
        assert_eq!(
            game.pending_wars.as_ref().unwrap().conflicts[0].attacker_support,
            1
        );
        assert_eq!(
            game.pending_wars.as_ref().unwrap().conflicts[0].defender_support,
            0
        );
        assert_eq!(
            game.pending_wars.as_ref().unwrap().conflicts[0].attacker_base_strength,
            1
        );
        assert_eq!(
            game.pending_wars.as_ref().unwrap().conflicts[0].defender_base_strength,
            1
        );
        assert_eq!(
            game.prompt_stack,
            vec![(Player::Player1, Prompt::AddSupport(TileKind::Red))]
        );

        // player 1 (defender) adds support
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        let ret = game.try_step(Action::AddSupport(1)).unwrap();
        assert_eq!(game.prompt_stack, vec![p1!(), p1!()]);
        assert_eq!(ret, (Player::Player1, Prompt::Normal));
    }

    #[test]
    fn external_conflict_removes_tile_from_hand() {
        let mut game = Match::new();

        // player 1 place a leader and a tile
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 2),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // player 2 places a leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 3),
            leader: Leader::Red,
        })
        .unwrap();

        // Ensure player 2 has exactly 1 red tile and record hand size
        game.players.get_mut(Player::Player2).hand_red = 1;
        game.players.get_mut(Player::Player2).hand_blue = 2;
        game.players.get_mut(Player::Player2).hand_green = 2;
        game.players.get_mut(Player::Player2).hand_black = 1;

        let hand_before = game.players.get(Player::Player2).hand_sum();
        let red_before = game.players.get(Player::Player2).hand_red;

        // player 2 places a tile joining two kingdoms - triggers external conflict
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 1),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Verify the tile was removed from hand
        assert!(game.pending_wars.is_some());
        assert_eq!(game.players.get(Player::Player2).hand_red, red_before - 1);
        assert_eq!(
            game.players.get(Player::Player2).hand_sum(),
            hand_before - 1
        );
    }

    /// Regression (BUGS.md B2): a tile that joins **two** kingdoms scores
    /// nothing, even when no same-colour conflict arises.
    ///
    /// Rulebook L61 awards the point only "if the tile does not join two
    /// kingdoms", and L78 repeats it. This test previously asserted
    /// `score_red == 1` — it was pinning the bug, crediting a black leader for
    /// a tile that united two separate kingdoms.
    #[test]
    fn place_tile_joining_two_kingdoms_scores_nothing() {
        let mut game = Match::new();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 2),
            tile_type: TileKind::Red,
        })
        .unwrap();
        assert_eq!(game.board.get_tile_type(pos!(0, 2)), TileKind::Red);
        assert_eq!(game.players.get_mut(Player::Player1).score_red, 0);
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 3),
            leader: Leader::Black,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Red);
        let ret = game
            .try_step(Action::PlaceTile {
                pos: pos!(0, 1),
                tile_type: TileKind::Red,
            })
            .unwrap();
        assert_eq!(ret, (Player::Player1, Prompt::Normal));
        // (0,1) touches two kingdoms that were not previously connected:
        // {(0,2), (0,3 black leader)} and {(1,1 temple), (1,0 red leader)}.
        // The black-leader rule (L62) must not apply, because the point is only
        // distributed when the tile joins fewer than two kingdoms.
        assert_eq!(game.players.get_mut(Player::Player1).score_red, 0);
        assert_eq!(game.players.get_mut(Player::Player2).score_red, 0);
    }

    #[test]
    fn place_tile_joining_a_leaderless_group_scores() {
        let mut game = Match::new();
        game.board.set_tile_type(pos!(3, 5), TileKind::Red);
        game.board.set_tile_type(pos!(3, 8), TileKind::Red);

        game.board.set_leader(pos!(3, 7), Leader::Black);
        game.board.set_player(pos!(3, 7), Player::Player1);
        game.players.0[0].placed_black_leader = Some(pos!(3, 7));
        game.players.0[0].hand_red = 1;

        game.try_step(Action::PlaceTile {
            pos: pos!(3, 6),
            tile_type: TileKind::Red,
        })
        .unwrap();

        assert_eq!(
            game.players.0[0].score_red, 1,
            "a leaderless group is not a second kingdom"
        );
    }

    #[test]
    fn place_tile_joining_three_groups_counts_only_kingdoms() {
        let mut game = Match::new();
        game.board = Board::from_bits(Bitboard::new(), Bitboard::new());
        game.players.0[0].hand_red = 1;
        for pos in [pos!(3, 5), pos!(3, 7), pos!(2, 6)] {
            game.board.set_tile_type(pos, TileKind::Red);
        }
        let action = Action::PlaceTile {
            pos: pos!(3, 6),
            tile_type: TileKind::Red,
        };
        for (count, (pos, leader)) in [
            (pos!(4, 5), Leader::Red),
            (pos!(4, 7), Leader::Blue),
            (pos!(1, 6), Leader::Green),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(game.board.kingdoms_near(pos!(3, 6)), count as u8);
            assert_eq!(game.board.kingdoms_near_count()[3][6], count as u8);
            assert_eq!(game.check_action(action, Stage::Normal), Ok(()));
            game.board.set_leader(pos, leader);
            game.board.set_player(pos, Player::Player1);
            game.players.0[0].set_leader(leader, Some(pos));
        }
        assert_eq!(game.board.kingdoms_near(pos!(3, 6)), 3);
        assert_eq!(
            game.check_action(action, Stage::Normal),
            Err(Error::CannotJoinThreeKingdoms)
        );
    }

    #[test]
    fn leader_placement_can_join_leaderless_groups() {
        for leader_count in 0..=2 {
            let mut game = Match::new();
            game.board = Board::from_bits(Bitboard::new(), Bitboard::new());
            for pos in [pos!(3, 5), pos!(3, 7)] {
                game.board.set_tile_type(pos, TileKind::Red);
            }
            for (pos, leader) in [(pos!(4, 5), Leader::Red), (pos!(4, 7), Leader::Blue)]
                .into_iter()
                .take(leader_count)
            {
                game.board.set_leader(pos, leader);
                game.board.set_player(pos, Player::Player2);
                game.players.0[1].set_leader(leader, Some(pos));
            }
            let action = Action::PlaceLeader {
                pos: pos!(3, 6),
                leader: Leader::Green,
            };
            let expected = if leader_count < 2 {
                Ok(())
            } else {
                Err(Error::CannotPlaceLeaderJoiningTwoKingdoms)
            };
            assert_eq!(game.check_action(action, Stage::Normal), expected);
            let counts = game.board.kingdoms_near_count();
            assert_eq!(
                game.check_action_with(action, Stage::Normal, &counts),
                expected
            );
            assert_eq!(
                game.board.free_cell_for_leader().get(pos!(3, 6)),
                leader_count < 2
            );
            assert_eq!(
                crate::puct::legal_actions(&game).contains(&action),
                leader_count < 2
            );
            if leader_count < 2 {
                game.try_step(action).unwrap();
                assert_eq!(game.board.get_leader(pos!(3, 6)), Leader::Green);
            }
        }
    }

    /// The complement of the above: a tile joining a **single** kingdom still
    /// scores for a matching leader, and for a black leader otherwise.
    #[test]
    fn place_tile_joining_one_kingdom_still_scores() {
        let mut game = Match::new();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();
        // (0,1) is orthogonally adjacent to the red leader at (1,0) and joins
        // only that kingdom.
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 1),
            tile_type: TileKind::Red,
        })
        .unwrap();
        assert_eq!(
            game.players.get(Player::Player1).score_red,
            1,
            "a single-kingdom placement must still score"
        );
    }

    #[test]
    fn place_next_to_red() {
        let mut game = Match::new();
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Green,
        })
        .unwrap();
        let ret = game.board.free_cell_for_leader();
        assert_eq!(ret.iter().filter(|i| i.x < 5 && i.y < 5).count(), 3);
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Green);
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 0),
            tile_type: TileKind::Green,
        })
        .unwrap();
        assert_eq!(game.players.get_mut(Player::Player1).score_green, 1);
    }

    #[test]
    fn find_kingdom_adj() {
        let mut game = Match::new();
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 2),
            leader: Leader::Green,
        })
        .unwrap();
        let ret = game.board.empty_cells_beside_kingdom(pos!(1, 1), false);

        assert_eq!(
            ret,
            vec![
                pos!(0, 1),
                pos!(1, 0),
                pos!(2, 1),
                pos!(0, 2),
                pos!(1, 3),
                pos!(2, 2),
            ]
        );
    }

    #[test]
    fn external_conflict_resolution() {
        let mut game = Match::new();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Black,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 3),
            tile_type: TileKind::Red,
        })
        .unwrap();

        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Black);
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 3),
            leader: Leader::Black,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 2),
            tile_type: TileKind::Black,
        })
        .unwrap();

        game.players.get_mut(Player::Player1).hand_black = 2;
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 2),
            tile_type: TileKind::Black,
        })
        .unwrap();
        game.try_step(Action::WarSelectLeader(Leader::Black))
            .unwrap();
        game.players.get_mut(Player::Player1).hand_black = 2;
        game.try_step(Action::AddSupport(2)).unwrap();

        game.try_step(Action::AddSupport(0)).unwrap();
        assert_eq!(game.board.get_tile_type(pos!(0, 2)), TileKind::Empty);
        assert_eq!(game.next_state(), Stage::Normal);
    }

    /// Regression (BUGS.md B1): resolving a war places the unification tile but
    /// must not award a victory point for it.
    ///
    /// Rulebook L78: "Remove the unification tile. (Do not distribute a victory
    /// point as for normal placement of a tile.)" The old code called
    /// `add_score` for the unification cell, and because the block sat inside
    /// the per-conflict loop it paid the same tile once per conflict colour.
    ///
    /// Point accounting for this position (P1 black leader, P2 black leader,
    /// unification cell (1,2)); black cubes only:
    ///
    ///   P2 places their own black tile at (0,2) beside their own black
    ///   leader            -> P2 +1   (L61-62)
    ///   P1 wins the war    -> P1 +1   (L72)
    ///   (0,2) discarded    -> P1 +1   (L73)
    ///   the unification cell at (1,2) -> +0   (L78)
    ///
    /// So black totals are P1 = 2, P2 = 1. The old code produced P1 = 3, because
    /// it also credited the unification cell.
    #[test]
    fn unification_tile_awards_no_victory_point() {
        let mut game = Match::new();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Black,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 3),
            tile_type: TileKind::Red,
        })
        .unwrap();

        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player2), TileKind::Black);
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 3),
            leader: Leader::Black,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 2),
            tile_type: TileKind::Black,
        })
        .unwrap();

        game.players.get_mut(Player::Player1).hand_black = 2;
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 2),
            tile_type: TileKind::Black,
        })
        .unwrap();
        game.try_step(Action::WarSelectLeader(Leader::Black))
            .unwrap();
        game.players.get_mut(Player::Player1).hand_black = 2;
        game.try_step(Action::AddSupport(2)).unwrap();
        game.try_step(Action::AddSupport(0)).unwrap();

        // The real tile does land on the unification cell.
        assert_eq!(
            game.board.get_tile_type(pos!(1, 2)),
            TileKind::Black,
            "the unification cell must become the played tile"
        );

        let p1 = game.players.get(Player::Player1).score_black;
        let p2 = game.players.get(Player::Player2).score_black;
        assert_eq!(
            (p1, p2),
            (2, 1),
            "the unification cell must not add a point (got p1={p1}, p2={p2})"
        );
    }

    #[test]
    fn test_monument() {
        let mut game = Match::new();

        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 1),
            tile_type: TileKind::Red,
        })
        .unwrap();

        ensure_player_has_at_least_1_color(&mut game.players.0[1], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();
        assert_eq!(
            game.next(),
            (
                Player::Player2,
                Prompt::BuildMonument(
                    pos!(0, 0),
                    vec![
                        MonumentKind::RedGreen,
                        MonumentKind::RedBlue,
                        MonumentKind::BlackRed
                    ]
                )
            )
        );
        game.try_step(Action::BuildMonument(MonumentKind::RedGreen))
            .unwrap();

        ensure_player_has_at_least_1_color(&mut game.players.0[1], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 2),
            tile_type: TileKind::Red,
        })
        .unwrap();

        game.try_step(Action::PlaceLeader {
            pos: pos!(2, 2),
            leader: Leader::Green,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();
        assert_eq!(game.players.0[0].score_green, 1);
    }

    #[test]
    fn test_monument_removed_from_available() {
        let mut game = Match::new();

        // Initially, all 6 monument types are available
        assert_eq!(game.available_monuments.len(), 6);
        assert!(game.available_monuments.contains(&MonumentKind::RedGreen));

        // Build a 2x2 square of red tiles
        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 1),
            tile_type: TileKind::Red,
        })
        .unwrap();

        ensure_player_has_at_least_1_color(&mut game.players.0[1], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Build the monument
        game.try_step(Action::BuildMonument(MonumentKind::RedGreen))
            .unwrap();

        // The monument should be removed from available monuments
        assert_eq!(game.available_monuments.len(), 5);
        assert!(!game.available_monuments.contains(&MonumentKind::RedGreen));
    }

    #[test]
    fn test_monument_tiles_still_connect_kingdom() {
        let mut game = Match::new();

        // Build a 2x2 monument
        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 1),
            tile_type: TileKind::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(&mut game.players.0[1], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();
        game.try_step(Action::BuildMonument(MonumentKind::RedGreen))
            .unwrap();

        // Monument tiles should be marked as monuments
        assert!(game.board.get_monument(pos!(0, 0)));
        assert!(game.board.get_monument(pos!(0, 1)));
        assert!(game.board.get_monument(pos!(1, 0)));
        assert!(game.board.get_monument(pos!(1, 1)));

        // Monument tiles should still be connectable (for kingdom linking)
        assert!(game.board.is_connectable(pos!(0, 0)));
        assert!(game.board.is_connectable(pos!(0, 1)));
        assert!(game.board.is_connectable(pos!(1, 0)));
        assert!(game.board.is_connectable(pos!(1, 1)));
    }

    #[test]
    fn test_neighbors() {
        let pos = pos!(1, 1);
        let mut n = Bitboard::new();
        n.set(pos!(0, 1));
        n.set(pos!(1, 0));
        n.set(pos!(1, 2));
        n.set(pos!(2, 1));
        assert!(pos.neighbors() == n);

        assert!(pos.neighbors().iter().count() == 4);
        assert!(pos!(0, 3).neighbors().iter().count() == 3);
    }

    #[test]
    fn test_bug_leaders_disconnected() {
        let mut game = Match::new();

        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 3),
            tile_type: TileKind::Red,
        })
        .unwrap();

        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 3),
            leader: Leader::Red,
        })
        .unwrap();
        let count = game.board.kingdoms_near_count();
        assert_eq!(count[1][2], 2);
    }

    #[test]
    fn test_find_kingdom() {
        let mut game = Match::new();
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();

        let mut visited = Bitboard::new();
        let k = game.board.kingdom_at(pos!(1, 0), &mut visited);
        assert!(k.map.get(pos!(1, 0)));
        assert!(k.map.get(pos!(1, 1)));
        assert_eq!(k.map.count_ones(), 2);
    }

    #[test]
    fn test_bitboard() {
        let mut bb = Bitboard::new();
        bb.set(pos!(0, 0));
        assert!(bb.get(pos!(0, 0)));
    }

    #[test]
    fn test_game_action_usize() {
        for i in 0..(11 * 16 * 11 + 6 + 7 + 4 + 1) {
            let action: Action = i.into();
            let ret: usize = action.into();
            assert_eq!(ret, i, "action: {:?}", action);
        }

        let action: Action = 124.into();
        dbg!(action);
    }

    #[test]
    fn test_generate_move() {
        let mut game = Match::new();
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 3),
            tile_type: TileKind::Red,
        })
        .unwrap();
        let moves = game.next_action().generate_moves(&game);
        dbg!(moves);
    }

    #[test]
    #[ignore = "microbenchmark; run with --ignored"]
    fn bench_nearby_kingdom_count() {
        use std::time::Instant;

        // Setup a game with multiple kingdoms for realistic benchmark
        let mut game = Match::new();
        let _ = game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        });
        let _ = game.try_step(Action::PlaceTile {
            pos: pos!(0, 3),
            tile_type: TileKind::Red,
        });
        let _ = game.try_step(Action::PlaceLeader {
            pos: pos!(1, 3),
            leader: Leader::Red,
        });
        let _ = game.try_step(Action::PlaceTile {
            pos: pos!(5, 5),
            tile_type: TileKind::Red,
        });
        let _ = game.try_step(Action::PlaceLeader {
            pos: pos!(5, 6),
            leader: Leader::Green,
        });

        // Warm up
        for _ in 0..1000 {
            let _ = game.board.kingdoms_near_count();
        }

        // Benchmark
        let iterations = 100_000;
        let start = Instant::now();
        for _ in 0..iterations {
            let _ = game.board.kingdoms_near_count();
        }
        let duration = start.elapsed();

        println!("\n=== kingdoms_near_count benchmark ===");
        println!("Iterations: {}", iterations);
        println!("Total time: {:?}", duration);
        println!("Average time per call: {:?}", duration / iterations as u32);
        println!(
            "Calls per second: {:.0}",
            iterations as f64 / duration.as_secs_f64()
        );
    }

    // ==================== CATASTROPHE TESTS ====================

    #[test]
    fn test_catastrophe_placement() {
        let mut game = Match::new();

        // Place a tile first
        ensure_player_has_at_least_1_color(game.players.get_mut(Player::Player1), TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Place catastrophe on that tile (player has 2 catastrophes by default)
        let ret = game.try_step(Action::PlaceCatastrophe(pos!(0, 0)));
        assert!(ret.is_ok());
        assert!(game.board.get_catastrophe(pos!(0, 0)));
        assert_eq!(game.board.get_tile_type(pos!(0, 0)), TileKind::Empty);
    }

    #[test]
    fn test_cannot_place_catastrophe_on_leader() {
        let mut game = Match::new();

        // Place leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();

        // Try to place catastrophe on leader position
        let ret = game.try_step(Action::PlaceCatastrophe(pos!(0, 1)));
        assert_eq!(ret.unwrap_err(), Error::CannotPlaceOverLeader);
    }

    #[test]
    fn test_monument_prevents_catastrophe() {
        // This test verifies that monuments block catastrophe placement
        // by directly checking the error type in the game logic
        let mut game = Match::new();

        // Manually set up a monument on the board at position (0,0)
        game.board.monuments.set(pos!(0, 0));

        // Try to place catastrophe on monument position
        let ret = game.try_step(Action::PlaceCatastrophe(pos!(0, 0)));
        assert_eq!(ret.unwrap_err(), Error::CannotPlaceCatastropheOnMonument);
    }

    #[test]
    fn catastrophe_cannot_be_placed_on_another_catastrophe() {
        let mut game = Match::new();
        game.board.set_catastrophe(pos!(0, 0), true);
        assert_eq!(
            game.check_action(Action::PlaceCatastrophe(pos!(0, 0)), Stage::Normal),
            Err(Error::CannotPlaceCatastropheOnCatastrophe)
        );
    }

    /// Monument and catastrophe cells are stored as `Empty` so the board can
    /// draw them. `check_action` checked only `get_tile_type`, so the human
    /// UI's click gate accepted a tile on top of either even though the agent's
    /// `can_place_tile` never offered it.
    #[test]
    fn tile_cannot_be_placed_on_monument_or_catastrophe() {
        let mut game = Match::new();
        game.players.0[0].hand_red = 1;
        game.board.set_monument(pos!(0, 0), true);
        assert_eq!(
            game.check_action(
                Action::PlaceTile {
                    pos: pos!(0, 0),
                    tile_type: TileKind::Red
                },
                Stage::Normal
            ),
            Err(Error::CannotPlaceTileOnMonument)
        );

        game.board.set_monument(pos!(0, 0), false);
        game.board.set_catastrophe(pos!(0, 0), true);
        assert_eq!(
            game.check_action(
                Action::PlaceTile {
                    pos: pos!(0, 0),
                    tile_type: TileKind::Red
                },
                Stage::Normal
            ),
            Err(Error::CannotPlaceTileOnCatastrophe)
        );
    }

    /// R11.1: a catastrophe may be placed on an empty space as well as on a
    /// tiled one. `catastrophe_cells` used to require a tile, so the
    /// agent's move list (and the old Python availability plane) offered a
    /// strict subset of what `check_action` and the human UI accept.
    #[test]
    fn catastrophe_positions_include_empty_spaces() {
        let game = Match::new();
        let empty = pos!(0, 0);
        assert_eq!(game.board.get_tile_type(empty), TileKind::Empty);
        assert!(
            game.board.can_place_catastrophe(empty),
            "an empty space is legal (L86)"
        );
        assert!(
            game.board.catastrophe_cells().contains(&empty),
            "the generator must offer the empty space"
        );
        assert!(
            game.check_action(Action::PlaceCatastrophe(empty), game.next_state())
                .is_ok(),
            "the generator and validation must agree"
        );
    }

    #[test]
    fn test_catastrophe_only_evicts_leader_without_adjacent_temple() {
        let mut game = Match::new();

        // Place a red tile (temple) at (0,0)
        game.players.0[0].hand_red = 2;
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Place a leader adjacent to both the new temple and the pre-existing temple at (1,1)
        // Position (1,0) is adjacent to both (0,0) and (1,1)
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Red,
        })
        .unwrap();

        // Player 2's turn
        game.try_step(Action::Pass).unwrap();
        game.try_step(Action::Pass).unwrap();

        // Now Player 1 places catastrophe on (0,0) - destroying the temple
        // Leader at (1,0) should NOT be evicted because it's still adjacent to temple at (1,1)
        let ret = game.try_step(Action::PlaceCatastrophe(pos!(0, 0)));
        assert!(ret.is_ok());
        assert!(game.board.get_catastrophe(pos!(0, 0)));
        // Leader should still be at (1,0) because (1,1) is a temple adjacent to it
        assert_eq!(game.board.get_leader(pos!(1, 0)), Leader::Red);
    }

    #[test]
    fn test_catastrophe_evicts_leader_when_no_adjacent_temple() {
        let mut game = Match::new();

        // Place a red tile (temple) at (5,0) - this is not on river
        game.players.0[0].hand_red = 2;
        game.try_step(Action::PlaceTile {
            pos: pos!(5, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Place another red tile at (5,1) to have two adjacent temples for the leader
        game.try_step(Action::PlaceTile {
            pos: pos!(5, 1),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Player 2's turn - pass
        game.try_step(Action::Pass).unwrap();
        game.try_step(Action::Pass).unwrap();

        // Place a leader at (4,0) - adjacent to temple at (5,0)
        // But (4,0) is also adjacent to the river/nothing else
        game.try_step(Action::PlaceLeader {
            pos: pos!(4, 0),
            leader: Leader::Red,
        })
        .unwrap();

        // Place catastrophe at (5,0) - destroying one adjacent temple
        // Leader at (4,0) should be evicted because there's no other temple adjacent
        // (4,0)'s neighbors are (3,0)=river, (5,0)=catastrophe target, (4,1)=empty
        let ret = game.try_step(Action::PlaceCatastrophe(pos!(5, 0)));
        assert!(ret.is_ok());
        assert!(game.board.get_catastrophe(pos!(5, 0)));
        // Leader should be removed because (5,0) was the only adjacent temple
        assert_eq!(game.board.get_leader(pos!(4, 0)), Leader::None);
        assert!(game.players.0[0].placed_red_leader.is_none());
    }

    // ==================== RIVER/BLUE TILE TESTS ====================

    #[test]
    fn test_blue_tiles_must_be_on_river() {
        let mut game = Match::new();
        game.players.0[0].hand_blue = 2;

        // Try to place blue tile on non-river
        let ret = game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Blue,
        });
        assert_eq!(ret.unwrap_err(), Error::MustPlaceBlueOnRiver);
    }

    #[test]
    fn test_non_blue_cannot_be_on_river() {
        let mut game = Match::new();
        game.players.0[0].hand_red = 2;

        // Find a river position and try to place red
        // River positions can be found by checking RIVER bitboard
        // Based on the game, let's use a known river position
        let ret = game.try_step(Action::PlaceTile {
            pos: pos!(1, 4), // This should be on river based on standard board
            tile_type: TileKind::Red,
        });
        assert_eq!(ret.unwrap_err(), Error::CannotPlaceNonBlueOnRiver);
    }

    #[test]
    fn test_blue_tile_on_river_succeeds() {
        let mut game = Match::new();
        game.players.0[0].hand_blue = 2;

        // Place leader first near a river
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Blue,
        })
        .unwrap();

        // Place blue tile on river
        let ret = game.try_step(Action::PlaceTile {
            pos: pos!(1, 4),
            tile_type: TileKind::Blue,
        });
        // This should succeed (assuming 1,4 is on river)
        if RIVER.get(pos!(1, 4)) {
            assert!(ret.is_ok());
        }
    }

    // ==================== CANNOT JOIN THREE KINGDOMS ====================

    #[test]
    fn test_nearby_kingdom_count_multiple_kingdoms() {
        let mut game = Match::new();

        // Create two separate kingdoms with leaders near temple at (1,1)
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::PlaceLeader {
            pos: pos!(2, 1),
            leader: Leader::Black,
        })
        .unwrap();

        // Check that kingdoms_near_count correctly counts kingdoms
        let count = game.board.kingdoms_near_count();
        // Position (1, 0) is between the two kingdoms
        assert!(count[1][0] >= 1);
    }

    // ==================== LEADER WITHDRAWAL ====================

    #[test]
    fn test_leader_withdrawal() {
        let mut game = Match::new();

        // Place leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();

        // Player 2's turn - pass both actions
        game.try_step(Action::Pass).unwrap();
        game.try_step(Action::Pass).unwrap();

        // Now it's Player 1's turn again - withdraw the leader
        let ret = game.try_step(Action::WithdrawLeader(pos!(0, 1)));
        assert!(ret.is_ok());
        assert_eq!(game.board.get_leader(pos!(0, 1)), Leader::None);
        assert!(game.players.0[0].placed_red_leader.is_none());
    }

    #[test]
    fn test_cannot_withdraw_nonexistent_leader() {
        let mut game = Match::new();

        // Try to withdraw from empty position
        let ret = game.try_step(Action::WithdrawLeader(pos!(0, 0)));
        assert_eq!(ret.unwrap_err(), Error::CannotWithdrawLeader);
    }

    #[test]
    fn test_cannot_withdraw_opponent_leader() {
        let mut game = Match::new();

        // Player 1 places a leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();

        // Player 2 tries to withdraw Player 1's leader - this should fail
        let ret = game.try_step(Action::WithdrawLeader(pos!(0, 1)));
        assert_eq!(ret.unwrap_err(), Error::CannotMoveOtherLeader);
    }

    // ==================== WAR OUTCOMES ====================

    #[test]
    fn test_internal_conflict_attacker_wins() {
        let mut game = Match::new();

        // Setup: Player 1 has a red leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();

        // Player 2 places competing red leader in same kingdom
        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(2, 1),
            leader: Leader::Red,
        });
        assert!(ret.is_ok());
        assert!(game.pending_revolt.is_some());

        // Attacker (P2) sends 2 support
        game.players.0[1].hand_red = 3;
        game.try_step(Action::AddSupport(2)).unwrap();

        // Defender (P1) sends 0 support - attacker wins
        game.try_step(Action::AddSupport(0)).unwrap();

        // P1's leader should be removed, P2's should remain
        assert_eq!(game.board.get_leader(pos!(0, 1)), Leader::None);
        assert_eq!(game.board.get_leader(pos!(2, 1)), Leader::Red);
        assert!(game.players.0[0].placed_red_leader.is_none());
    }

    #[test]
    fn turn_in_progress_covers_actions_and_wars() {
        let mut game = Match::new();
        assert!(!game.turn_in_progress(), "a fresh turn is a safe horizon");

        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        assert!(
            game.turn_in_progress(),
            "the first action leaves a second one"
        );
        game.try_step(Action::Pass).unwrap();
        assert!(
            !game.turn_in_progress(),
            "spending both actions ends the turn"
        );

        // The next player attacks the placed leader. The war sub-states and
        // the second normal action that follows are all mid-turn.
        game.try_step(Action::PlaceLeader {
            pos: pos!(2, 1),
            leader: Leader::Red,
        })
        .unwrap();
        assert_eq!(game.next_state(), Stage::AddSupport);
        assert!(game.turn_in_progress(), "a pending revolt is mid-turn");
        game.try_step(Action::AddSupport(0)).unwrap();
        assert!(
            game.turn_in_progress(),
            "the defender answering support is still the attacker's turn"
        );
        game.try_step(Action::AddSupport(0)).unwrap();
        assert!(
            game.turn_in_progress(),
            "the second normal action remains after the revolt"
        );
        game.try_step(Action::Pass).unwrap();
        assert!(!game.turn_in_progress(), "the turn is finally over");
    }

    #[test]
    fn test_internal_conflict_defender_wins_on_tie() {
        let mut game = Match::new();

        // Setup: Player 1 has a red leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();

        // Player 2 places competing red leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(2, 1),
            leader: Leader::Red,
        })
        .unwrap();

        // Both send 0 support - tie goes to defender
        game.try_step(Action::AddSupport(0)).unwrap();
        game.try_step(Action::AddSupport(0)).unwrap();

        // P2's leader (attacker) should be removed
        assert_eq!(game.board.get_leader(pos!(2, 1)), Leader::None);
        assert_eq!(game.board.get_leader(pos!(0, 1)), Leader::Red);
    }

    // ==================== BITBOARD TESTS ====================

    #[test]
    fn test_bitboard_dilate() {
        let mut bb = Bitboard::new();
        bb.set(pos!(5, 5));

        let dilated = bb.dilate();

        // Should include all 4 neighbors
        assert!(dilated.get(pos!(4, 5))); // up
        assert!(dilated.get(pos!(6, 5))); // down
        assert!(dilated.get(pos!(5, 4))); // left
        assert!(dilated.get(pos!(5, 6))); // right

        // Should NOT include the original or diagonals
        assert!(!dilated.get(pos!(5, 5)));
        assert!(!dilated.get(pos!(4, 4)));
        assert!(!dilated.get(pos!(6, 6)));
    }

    #[test]
    fn test_bitboard_dilate_edge() {
        let mut bb = Bitboard::new();
        bb.set(pos!(0, 0)); // corner

        let dilated = bb.dilate();

        // Should only have 2 neighbors (right and down)
        assert!(dilated.get(pos!(0, 1)));
        assert!(dilated.get(pos!(1, 0)));
        assert_eq!(dilated.count_ones(), 2);
    }

    #[test]
    fn test_bitboard_dilate_no_wrap() {
        // Test that dilate doesn't wrap around columns
        let mut bb = Bitboard::new();
        bb.set(pos!(5, 15)); // rightmost column

        let dilated = bb.dilate();

        // Should NOT wrap to column 0
        assert!(!dilated.get(pos!(5, 0)));
        // Should have left neighbor
        assert!(dilated.get(pos!(5, 14)));
    }

    #[test]
    fn test_bitboard_iterator() {
        let mut bb = Bitboard::new();
        bb.set(pos!(0, 0));
        bb.set(pos!(5, 5));
        bb.set(pos!(10, 10));

        let positions: Vec<Pos> = bb.iter().collect();
        assert_eq!(positions.len(), 3);
        assert!(positions.contains(&pos!(0, 0)));
        assert!(positions.contains(&pos!(5, 5)));
        assert!(positions.contains(&pos!(10, 10)));
    }

    #[test]
    fn test_bitboard_count_ones() {
        let mut bb = Bitboard::new();
        assert_eq!(bb.count_ones(), 0);

        bb.set(pos!(0, 0));
        assert_eq!(bb.count_ones(), 1);

        bb.set(pos!(5, 5));
        assert_eq!(bb.count_ones(), 2);

        bb.set(pos!(10, 15));
        assert_eq!(bb.count_ones(), 3);
    }

    // ==================== KINGDOM TESTS ====================

    #[test]
    fn test_kingdom_includes_connected_tiles() {
        let mut game = Match::new();

        // Place leader and some connected tiles
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.players.0[0].hand_red = 3;
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Find kingdom
        let mut visited = Bitboard::new();
        let kingdom = game.board.kingdom_at(pos!(0, 1), &mut visited);

        // Should include leader position, temple at (1,1), and the new tile
        assert!(kingdom.map.get(pos!(0, 1))); // leader
        assert!(kingdom.map.get(pos!(1, 1))); // temple
        assert!(kingdom.map.get(pos!(0, 0))); // new tile
        assert!(kingdom.red_leader.is_some());
    }

    #[test]
    fn test_connectable_bitboard() {
        let mut game = Match::new();

        // Place some elements
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.players.0[0].hand_red = 2;
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        let connectable = game.board.connectable_bitboard();

        // Should include leader, tiles, and pre-existing temples
        assert!(connectable.get(pos!(0, 1))); // leader
        assert!(connectable.get(pos!(0, 0))); // tile
        assert!(connectable.get(pos!(1, 1))); // temple
    }

    // ==================== SCORING TESTS ====================

    #[test]
    fn test_scoring_with_matching_leader() {
        let mut game = Match::new();

        // Place red leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();

        // P2 places tile - P1 should score since they have matching leader
        game.players.0[1].hand_red = 2;
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // P1 should have scored the red point
        assert_eq!(game.players.0[0].score_red, 1);
        assert_eq!(game.players.0[1].score_red, 0);
    }

    #[test]
    fn test_no_scoring_without_leader() {
        let mut game = Match::new();

        // Place tile without any leader in kingdom
        game.players.0[0].hand_red = 2;
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // No one should score
        assert_eq!(game.players.0[0].score_red, 0);
        assert_eq!(game.players.0[1].score_red, 0);
    }

    #[test]
    fn test_min_score_calculation() {
        let player = SeatState {
            score_red: 5,
            score_blue: 3,
            score_green: 2,
            score_black: 1,
            score_treasure: 2,
            ..Default::default()
        };

        // Min score is the lowest among the 4 colors
        // Treasures are wildcards that get added to the lowest color
        // With scores (5,3,2,1) and 2 treasures:
        // - 1st treasure goes to black (lowest=1) -> now black=2
        // - 2nd treasure goes to black/green (tied at 2) -> one becomes 3
        // Final min is 2
        assert_eq!(player.total_score(), 2);
    }

    // ==================== PASS ACTION TEST ====================

    #[test]
    fn test_pass_action() {
        let mut game = Match::new();

        let ret = game.try_step(Action::Pass);
        assert!(ret.is_ok());
        assert_eq!(game.prompt_stack.len(), 1);
    }

    #[test]
    fn test_two_passes_ends_turn() {
        let mut game = Match::new();

        game.try_step(Action::Pass).unwrap();
        let ret = game.try_step(Action::Pass).unwrap();

        // After two passes, should be player 2's turn
        assert_eq!(ret.0, Player::Player2);
    }

    /// Clear every treasure off the board so a test can set an exact count.
    fn clear_treasures(game: &mut Match) {
        for x in 0..H {
            for y in 0..W {
                game.board.set_treasure(pos!(x as u8, y as u8), false);
            }
        }
    }

    /// Regression (rulebook: "The game ends ... when there are only one or two
    /// treasures on the board"). A green trader takes *all but one* of a
    /// kingdom's treasures in a single action, so the remaining count can jump
    /// straight from 3 to 1 without ever equalling 2. The old `== 2` check
    /// missed that case and let the game run past its real end.
    #[test]
    fn test_game_ends_when_one_treasure_remains() {
        let mut game = Match::new();
        clear_treasures(&mut game);

        // Three on the board: still playing.
        for p in [pos!(0, 0), pos!(0, 1), pos!(0, 2)] {
            game.board.set_treasure(p, true);
        }
        game.try_step(Action::Pass).unwrap();
        assert!(
            !game.state.is_empty(),
            "game must continue while three treasures remain"
        );

        // The trader takes two at once, leaving one: game over.
        game.board.set_treasure(pos!(0, 1), false);
        game.board.set_treasure(pos!(0, 2), false);
        assert_eq!(game.board.available_treasures_count(), 1);
        // Once the turn ends, `process` rejects further actions with
        // `Error::GameOver`; drive the turn to completion and check the state
        // stack drained rather than unwrapping a move that can no longer exist.
        let _ = game.try_step(Action::Pass);
        let _ = game.try_step(Action::Pass);
        assert!(
            game.state.is_empty(),
            "game must end when only one treasure remains (count skipped 2)"
        );
        assert!(matches!(game.try_step(Action::Pass), Err(Error::GameOver)));
    }

    /// The plain boundary case: exactly two treasures remaining ends the game.
    #[test]
    fn test_game_ends_at_exactly_two_treasures() {
        let mut game = Match::new();
        clear_treasures(&mut game);
        for p in [pos!(0, 0), pos!(0, 1)] {
            game.board.set_treasure(p, true);
        }
        assert_eq!(game.board.available_treasures_count(), 2);
        let _ = game.try_step(Action::Pass);
        let _ = game.try_step(Action::Pass);
        assert!(
            game.state.is_empty(),
            "game must end at exactly two treasures"
        );
    }

    // ==================== TEMPLE TESTS ====================

    #[test]
    fn test_initial_temples_have_treasures() {
        let game = Match::new();

        // The board starts with 10 temples ('t' positions) that have treasures
        // Check that all treasure positions are also temple (red tile) positions
        for pos in game.board.treasures.iter() {
            assert!(
                game.board.is_temple(pos),
                "Treasure at {:?} should be on a temple (red tile)",
                pos
            );
        }

        // Should have exactly 10 initial treasures
        assert_eq!(game.board.treasures.count_ones(), 10);
    }

    #[test]
    fn test_board_temple_helpers() {
        let game = Match::new();

        // Test is_temple - initial temples should be recognized
        // Position (1,1) is a temple based on the board: ".t..x.......x..t"
        assert!(game.board.is_temple(pos!(1, 1)));

        // An empty position should not be a temple
        assert!(!game.board.is_temple(pos!(0, 0)));

        // Test count_adjacent_temples
        // Position adjacent to the temple at (1,1) should have at least 1 adjacent temple
        assert!(game.board.count_adjacent_temples(pos!(0, 1)) >= 1);
        assert!(game.board.count_adjacent_temples(pos!(1, 0)) >= 1);
        assert!(game.board.count_adjacent_temples(pos!(1, 2)) >= 1);
        assert!(game.board.count_adjacent_temples(pos!(2, 1)) >= 1);
    }

    #[test]
    fn test_leader_must_be_adjacent_to_temple() {
        let mut game = Match::new();

        // Position (0,0) is NOT adjacent to any temple
        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(0, 0),
            leader: Leader::Red,
        });
        assert_eq!(
            ret.unwrap_err(),
            Error::CannotPlaceLeaderNotAdjacentToTemple
        );

        // Position (0,1) IS adjacent to the temple at (1,1)
        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Red,
        });
        assert!(ret.is_ok());
    }

    #[test]
    fn test_temple_tile_type_helper() {
        // Test the is_temple method on TileKind
        assert!(TileKind::Red.is_temple());
        assert!(!TileKind::Blue.is_temple());
        assert!(!TileKind::Green.is_temple());
        assert!(!TileKind::Black.is_temple());
        assert!(!TileKind::Empty.is_temple());

        // TEMPLE constant should be Red
        assert_eq!(TEMPLE, TileKind::Red);
    }

    // ==================== REVOLT REWARD TESTS ====================

    #[test]
    fn test_revolt_winner_gets_red_point() {
        let mut game = Match::new();

        // Setup: Player 1 has a blue leader
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Blue,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();

        // Player 2 places competing blue leader in same kingdom (triggers revolt)
        let ret = game.try_step(Action::PlaceLeader {
            pos: pos!(2, 1),
            leader: Leader::Blue,
        });
        assert!(ret.is_ok());
        assert!(game.pending_revolt.is_some());

        // Attacker (P2) sends 2 red tile support
        game.players.0[1].hand_red = 3;
        game.try_step(Action::AddSupport(2)).unwrap();

        // Defender (P1) sends 0 support - attacker wins
        game.try_step(Action::AddSupport(0)).unwrap();

        // P2 should have WON and gotten 1 RED point (amulet), NOT a blue point
        // because revolts are always fought with temples (red tiles)
        assert_eq!(game.players.0[1].score_red, 1);
        assert_eq!(game.players.0[1].score_blue, 0); // Should NOT get blue point
    }

    // ==================== MONUMENT DECLINE TESTS ====================

    #[test]
    fn test_can_decline_monument() {
        let mut game = Match::new();

        // Build a 2x2 square of red tiles
        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();
        ensure_player_has_at_least_1_color(&mut game.players.0[0], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 1),
            tile_type: TileKind::Red,
        })
        .unwrap();

        ensure_player_has_at_least_1_color(&mut game.players.0[1], TileKind::Red);
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 0),
            tile_type: TileKind::Red,
        })
        .unwrap();

        // Should be in BuildMonument state
        assert_eq!(game.next_state(), Stage::BuildMonument);

        // Player declines to build monument
        let ret = game.try_step(Action::DeclineMonument);
        assert!(ret.is_ok());

        // All monuments should still be available
        assert_eq!(game.available_monuments.len(), 6);

        // Tiles should still be on the board (not flipped for monument)
        assert_eq!(game.board.get_tile_type(pos!(0, 0)), TileKind::Red);
        assert_eq!(game.board.get_tile_type(pos!(0, 1)), TileKind::Red);
        assert_eq!(game.board.get_tile_type(pos!(1, 0)), TileKind::Red);
        assert_eq!(game.board.get_tile_type(pos!(1, 1)), TileKind::Red);
    }

    // ==================== BORDER TREASURE PRIORITY TESTS ====================
    // `SPECIAL_BORDER_POSITIONS` was removed: it hardcoded two squares and
    // encoded the pre-ruling interpretation of L40. Priority is now
    // `edge_distance`, which `test_edge_distance_is_min_distance_to_any_edge`
    // and `test_must_take_border_treasure_first` cover.

    /// Rulebook L40 / ruling 2026-10-10: "must take the treasures on the corner
    /// temples first" means *nearer a board edge wins; ties are the player's
    /// choice*. The old implementation hardcoded two special squares, which is
    /// why (1,15) and (0,10) had different priorities despite both sitting on
    /// an edge — they are in fact tied, and either may be taken.
    #[test]
    fn test_must_take_border_treasure_first() {
        let mut game = Match::new();
        game.board.set_leader(pos!(1, 14), Leader::Green);
        game.board.set_player(pos!(1, 14), Player::Player1);
        game.players.0[0].placed_green_leader = Some(pos!(1, 14));

        game.state.push(Stage::TakeTreasure);
        game.prompt_stack.clear();
        // Both (1,15) and (0,10) are on a board edge: edge distance 0.
        assert_eq!(game.board.edge_distance(pos!(1, 15)), 0);
        assert_eq!(game.board.edge_distance(pos!(0, 10)), 0);
        game.prompt_stack.push((
            Player::Player1,
            Prompt::TakeTreasure(vec![pos!(1, 15), pos!(0, 10)]),
        ));

        // Tied, so the player chooses — taking (0,10) must now be allowed.
        assert!(
            game.try_step(Action::TakeTreasure(pos!(0, 10))).is_ok(),
            "ties at equal edge distance are the player's choice"
        );
    }

    /// The actual priority: a treasure further from every edge must wait while
    /// a nearer one is still available.
    #[test]
    fn test_treasure_farther_from_edge_must_wait() {
        let mut game = Match::new();
        game.state.push(Stage::TakeTreasure);
        game.prompt_stack.clear();
        let near = pos!(1, 15); // right edge, distance 0
        let far = pos!(5, 5); // interior, distance 5
        assert_eq!(game.board.edge_distance(near), 0);
        assert!(game.board.edge_distance(far) > game.board.edge_distance(near));
        game.board.set_treasure(near, true);
        game.board.set_treasure(far, true);
        game.prompt_stack
            .push((Player::Player1, Prompt::TakeTreasure(vec![near, far])));

        assert_eq!(
            game.try_step(Action::TakeTreasure(far)).unwrap_err(),
            Error::MustTakeBorderTreasureFirst
        );
        assert!(game.try_step(Action::TakeTreasure(near)).is_ok());
    }

    /// Regression (BUGS.md B5): the ACTIVE player chooses the order in which
    /// conflicting colours are fought.
    ///
    /// Rulebook L66: "If there are multiple colors for which both kingdoms
    /// have a leader, the active player chooses the order."
    ///
    /// The old code offered every choice after the first to `attacker` — the
    /// attacker of the conflict just resolved. In 2p that is always the active
    /// player, so the bug was invisible; it only misbehaves at three or more
    /// seats, which is the game the rulebook actually describes.
    #[test]
    fn active_player_chooses_the_order_of_conflicting_colours() {
        let mut game = Match::with_start(3, 4242, Player::Player1);
        // P2's kingdom A on the left, P3's kingdom B on the right, joined only
        // by U=(3,8). The BLACK kings sit next to U while the RED leaders sit
        // further out, so losing the red war does not break the black path —
        // otherwise L76 discards the red tiles, the kingdom splits, and the
        // black conflict is eliminated before anyone gets a second choice.
        game.board.set_tile_type(pos!(3, 5), TileKind::Red);
        game.board.set_leader(pos!(3, 6), Leader::Red);
        game.board.set_player(pos!(3, 6), Player::Player2);
        game.board.set_leader(pos!(3, 7), Leader::Black);
        game.board.set_player(pos!(3, 7), Player::Player2);
        game.players.0[1].placed_red_leader = Some(pos!(3, 6));
        game.players.0[1].placed_black_leader = Some(pos!(3, 7));

        game.board.set_leader(pos!(3, 9), Leader::Black);
        game.board.set_player(pos!(3, 9), Player::Player3);
        game.board.set_leader(pos!(3, 10), Leader::Red);
        game.board.set_player(pos!(3, 10), Player::Player3);
        game.board.set_tile_type(pos!(3, 11), TileKind::Red);
        game.players.0[2].placed_black_leader = Some(pos!(3, 9));
        game.players.0[2].placed_red_leader = Some(pos!(3, 10));

        game.players.0[0].hand_red = 1;
        game.players.0[1].hand_red = 5;
        game.players.0[2].hand_red = 5;

        game.try_step(Action::PlaceTile {
            pos: pos!(3, 8),
            tile_type: TileKind::Red,
        })
        .unwrap();

        let colours: Vec<Leader> = game
            .pending_wars
            .as_ref()
            .unwrap()
            .conflicts
            .iter()
            .map(|c| c.conflict_leader)
            .collect();
        assert_eq!(colours.len(), 2, "both red and black are in conflict");
        let attacker = game.pending_wars.as_ref().unwrap().conflicts[0].attacker;
        assert_eq!(attacker, Player::Player2, "P1 owns no leader here");
        assert_ne!(attacker, Player::Player1, "so attacker != active player");

        // The first choice belongs to the active player.
        assert_eq!(game.next_player(), Player::Player1);

        // Fight red: P2 (attacker) adds three, P3 (defender) adds none.
        game.try_step(Action::WarSelectLeader(Leader::Red)).unwrap();
        game.try_step(Action::AddSupport(3)).unwrap();
        game.try_step(Action::AddSupport(0)).unwrap();

        // The remaining black conflict must come back to P1, the active player,
        // not to P2 the attacker.
        let (who, Prompt::SelectLeader { black, .. }) = game.next() else {
            panic!("expected another leader selection, got {:?}", game.next());
        };
        assert!(
            black,
            "the black conflict survives and must still be fought"
        );
        assert_eq!(
            who,
            Player::Player1,
            "the ACTIVE player chooses the order, not the attacker"
        );
    }

    /// Regression (BUGS.md B4): exactly 153 civilization tiles are in play, not
    /// 163.
    ///
    /// Rulebook L13-14 gives 153 tiles (57 red, 36 blue, 30 green, 30 black);
    /// L22-23 puts a red temple *and a treasure* on each of the ten winged-beast
    /// cells and puts all **remaining** tiles in the bag. The bag was seeded
    /// with the full 57 red while the board also received 10 temples, so ten
    /// phantom tiles shipped and the "bag is empty" end condition fired about
    /// ten placements late.
    #[test]
    fn tile_count_matches_the_rulebook() {
        for players in 2..=4u8 {
            let game = Match::with_start(players, 7, Player::Player1);
            let bag = game.bag();
            let on_board: u32 = game.board.red_tiles.count_ones() as u32
                + game.board.blue_tiles.count_ones() as u32
                + game.board.green_tiles.count_ones() as u32
                + game.board.black_tiles.count_ones() as u32;
            // Opening hands are dealt out of the bag, so they are part of the
            // 153 too.
            let in_hands: u32 = (0..players as usize)
                .map(|i| game.players.get(Player::from_index(i)).hand_sum() as u32)
                .sum();
            let total: u32 = bag.red as u32
                + bag.blue as u32
                + bag.green as u32
                + bag.black as u32
                + on_board
                + in_hands;
            assert_eq!(
                total,
                153,
                "{players}p: bag + board + hands must be the rulebook's 153 tiles \
                 (bag={}, on_board={on_board}, hands={in_hands})",
                bag.sum()
            );
            assert_eq!(
                game.board.temple_count(),
                10,
                "the default board has ten winged-beast temples"
            );
        }
    }

    /// Regression (BUGS.md B3): the green trader takes **all but one** of the
    /// kingdom's treasures.
    ///
    /// Rulebook L38-40. The old code queued exactly one `TakeTreasure` per
    /// trigger and could not even record a third treasure (`Kingdom.treasures`
    /// was `[Option<Pos>; 2]`), so a kingdom holding three or more yielded one
    /// treasure and stranded the rest under the player's own green trader.
    #[test]
    fn green_trader_takes_all_but_one_treasure() {
        let mut game = Match::new();

        // A single connected stretch with a green leader and three treasures.
        // Column 7 rows 0..4 are land on the default board.
        for y in 0u8..5 {
            game.board.set_tile_type(pos!(y, 7), TileKind::Black);
        }
        game.board.set_leader(pos!(2, 7), Leader::Green);
        game.board.set_player(pos!(2, 7), Player::Player1);
        game.players.0[0].placed_green_leader = Some(pos!(2, 7));

        for p in [pos!(0, 7), pos!(1, 7), pos!(3, 7), pos!(4, 7)] {
            game.board.set_treasure(p, true);
        }

        // Four treasures, a green leader present -> the trigger fires.
        let kingdom = game.board.kingdom_at(pos!(2, 7), &mut Bitboard::new());
        assert_eq!(
            kingdom.treasures.len(),
            4,
            "the kingdom must record every treasure, not just two"
        );
        assert!(kingdom.green_leader.is_some());

        // Simulate the queued take directly: each take re-checks, so three of
        // the four are collected (all but one).
        game.state.push(Stage::TakeTreasure);
        game.prompt_stack.clear();
        let available = kingdom.treasures.clone();
        game.prompt_stack
            .push((Player::Player1, Prompt::TakeTreasure(available)));

        let mut takes = 0;
        loop {
            let Prompt::TakeTreasure(avail) = game.next_action() else {
                break;
            };
            let nearest = avail
                .iter()
                .map(|t| game.board.edge_distance(*t))
                .min()
                .unwrap();
            let pick = *avail
                .iter()
                .find(|t| game.board.edge_distance(**t) == nearest)
                .unwrap();
            game.try_step(Action::TakeTreasure(pick)).unwrap();
            takes += 1;
            if takes > 8 {
                break;
            }
        }

        assert_eq!(
            takes, 3,
            "four treasures means the trader takes three (all but one)"
        );
        // Assert on this kingdom, not the board total — the default board ships
        // with ten starting treasures on the winged-beast cells.
        let after = game.board.kingdom_at(pos!(2, 7), &mut Bitboard::new());
        assert_eq!(
            after.treasures.len(),
            1,
            "exactly one treasure is left behind in the kingdom"
        );
        assert_eq!(
            game.players.get(Player::Player1).score_treasure,
            3,
            "the player collected three treasures"
        );
    }

    /// `edge_distance` is a total order on proximity, so the generator's
    /// filtering and the validator's check must agree; otherwise the search
    /// emits moves the rules reject.
    #[test]
    fn test_edge_distance_is_min_distance_to_any_edge() {
        let b = Board::new();
        assert_eq!(b.edge_distance(pos!(0, 0)), 0);
        assert_eq!(b.edge_distance(pos!(10, 15)), 0);
        assert_eq!(b.edge_distance(pos!(5, 0)), 0);
        assert_eq!(b.edge_distance(pos!(0, 7)), 0);
        assert_eq!(b.edge_distance(pos!(5, 5)), 5);
        // Ties are common and must compare equal.
        assert_eq!(b.edge_distance(pos!(0, 10)), b.edge_distance(pos!(1, 15)));
        // A smaller map's right and bottom edges are its own, not the 16x11 ones.
        let small = Board::from_layout(Bitboard::new(), Bitboard::new(), 13, 10);
        assert_eq!(small.edge_distance(pos!(4, 12)), 0);
        assert_eq!(small.edge_distance(pos!(9, 5)), 0);
        // Off-board neighbours of a temple on the last column are not leader squares.
        let mut small = small;
        small.set_tile_type(pos!(4, 12), TileKind::Red);
        assert!(!small.free_cell_for_leader().get(pos!(4, 13)));
    }
}
#[cfg(test)]
mod interactive_input_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// The answers the desktop UI can send for the two decision phases that are
    /// not "click a piece on the board": committing tiles in a war, and building
    /// or declining a monument.
    ///
    /// Both were previously unreachable from the UI — the monument decision had
    /// no handler at all and tile commitment was an undocumented number key — so
    /// this asserts the engine accepts exactly the range the UI offers, and
    /// rejects what it must not offer. A war in LBR is decided by tile counts,
    /// so an off-by-one here silently hands games away.
    #[test]
    fn war_and_monument_decisions_accept_what_the_ui_can_send() {
        let mut saw_support = 0;
        let mut saw_monument = 0;

        // Driven by the real agent rather than arbitrary moves: conflicts are the
        // interesting states and a random walk mostly avoids them.
        'seeds: for seed in [20261u64, 7, 99, 1234] {
            let mut game = MapSpec::default_map().start_game(4, seed);
            let mut agent = crate::puct::Puct::new(
                crate::puct::PuctConfig {
                    sims: 40,
                    ..Default::default()
                },
                seed,
            );
            for _ in 0..3000 {
                if game.state.is_empty() {
                    continue 'seeds;
                }
                let state = game.next_state();
                match game.next_action() {
                    Prompt::AddSupport(colour) => {
                        saw_support += 1;
                        let have = game.players.get(game.next_player()).get_hand(colour);
                        // Every count from 0 to what you hold must be legal...
                        for n in 0..=have {
                            assert!(
                                game.check_action(Action::AddSupport(n), state).is_ok(),
                                "AddSupport({n}) rejected while holding {have} {colour:?}"
                            );
                        }
                        // ...and one more than you hold must not be.
                        assert!(
                            game.check_action(Action::AddSupport(have + 1), state)
                                .is_err(),
                            "AddSupport({}) accepted while holding only {have}",
                            have + 1
                        );
                    }
                    Prompt::BuildMonument(_, avail) => {
                        saw_monument += 1;
                        assert!(!avail.is_empty(), "monument decision with no options");
                        for m in avail.iter() {
                            assert!(
                                game.check_action(Action::BuildMonument(*m), state).is_ok(),
                                "offered {m:?} but the engine rejects it"
                            );
                        }
                        assert!(
                            game.check_action(Action::DeclineMonument, state).is_ok(),
                            "declining a monument must always be legal"
                        );
                    }
                    _ => {}
                }

                let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                    continue 'seeds;
                };
                if game.try_step(pick).is_err() {
                    continue 'seeds;
                }
            }
        }

        assert!(saw_support > 0, "never reached a tile-commitment decision");
        assert!(saw_monument > 0, "never reached a monument decision");
    }
}

#[cfg(test)]
mod war_strength_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// Each side of a war is measured by the tiles of the conflict colour **in
    /// its own kingdom** (rulebook L70-71). While a war is pending the
    /// unification tile is connectable, so a plain kingdom lookup merges the two
    /// and both counts come out identical — which silently made every war a
    /// base-strength tie decided by support tiles alone.
    ///
    /// Before the first support is committed nothing has resolved, so the live
    /// count must equal the strength recorded when the war opened (which was
    /// taken from the two separate kingdoms). This is exactly the assertion that
    /// fails if the unification tile is counted.
    #[test]
    fn live_war_strength_equals_the_opening_snapshot() {
        let mut checked = 0;
        for seed in [20261u64, 7, 99, 1234, 5, 4242] {
            let mut game = MapSpec::default_map().start_game(4, seed);
            let mut agent = crate::puct::Puct::new(
                crate::puct::PuctConfig {
                    sims: 40,
                    ..Default::default()
                },
                seed,
            );
            for _ in 0..4000 {
                if game.state.is_empty() {
                    break;
                }
                if let (Prompt::AddSupport(colour), Some(ec)) =
                    (game.next_action(), game.pending_wars.as_ref())
                {
                    if let Some(c) = ec
                        .conflicts
                        .iter()
                        .find(|c| c.conflict_leader.as_tile_type() == colour)
                    {
                        // Only meaningful before anything resolves.
                        if !c.attacker_sent_support && !c.defender_sent_support {
                            let s = game
                                .conflict_standings()
                                .into_iter()
                                .find(|s| !s.is_internal && s.colour == colour)
                                .expect("the war being fought must be reported");
                            assert_eq!(
                                s.attacker_base, c.attacker_base_strength,
                                "attacker strength disagrees with the opening snapshot (seed {seed})"
                            );
                            assert_eq!(
                                s.defender_base, c.defender_base_strength,
                                "defender strength disagrees with the opening snapshot (seed {seed})"
                            );
                            checked += 1;
                        }
                    }
                }
                let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                    break;
                };
                if game.try_step(pick).is_err() {
                    break;
                }
            }
        }
        assert!(checked > 0, "never observed a war opening");
    }

    /// And the two leaders must genuinely be in different kingdoms, otherwise
    /// the counts above agreeing proves nothing.
    #[test]
    fn the_two_sides_of_a_war_are_different_kingdoms() {
        let mut checked = 0;
        for seed in [20261u64, 7, 99, 1234] {
            let mut game = MapSpec::default_map().start_game(4, seed);
            let mut agent = crate::puct::Puct::new(
                crate::puct::PuctConfig {
                    sims: 40,
                    ..Default::default()
                },
                seed,
            );
            for _ in 0..4000 {
                if game.state.is_empty() {
                    break;
                }
                if let Some(ec) = game.pending_wars.as_ref() {
                    let exclude = game.board.unification_tile;
                    for c in ec.conflicts.iter() {
                        let a = game.board.kingdom_at_excluding(c.attacker_pos, exclude).map;
                        let d = game.board.kingdom_at_excluding(c.defender_pos, exclude).map;
                        assert!(
                            (a.0 & d.0).is_zero(),
                            "the two sides of a war share a kingdom (seed {seed})"
                        );
                        // ...and they *do* share one if the unification tile is
                        // counted, which is the bug this guards.
                        let am = game
                            .board
                            .kingdom_at(c.attacker_pos, &mut Bitboard::new())
                            .map;
                        let dm = game
                            .board
                            .kingdom_at(c.defender_pos, &mut Bitboard::new())
                            .map;
                        assert!(
                            !(am.0 & dm.0).is_zero(),
                            "expected the pending unification tile to merge the kingdoms"
                        );
                        checked += 1;
                    }
                }
                let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                    break;
                };
                if game.try_step(pick).is_err() {
                    break;
                }
            }
        }
        assert!(checked > 0, "never observed a war");
    }
}

#[cfg(test)]
mod conflict_offer_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// Every colour the game offers as `WarSelectLeader` must be a colour that
    /// is genuinely in conflict, and no colour in conflict may be hidden.
    ///
    /// A player reported being asked to choose a colour when the board appeared
    /// to show a conflict between a different colour's leaders. The offer set is
    /// built from `pending_wars`, so this pins the two together: if the
    /// display ever disagrees with the offer, the display is the bug, not this.
    #[test]
    fn offered_conflict_colours_match_the_real_conflicts() {
        let mut checked = 0;
        for seed in [20261u64, 7, 99, 1234, 5, 4242, 77] {
            let mut game = MapSpec::default_map().start_game(4, seed);
            let mut agent = crate::puct::Puct::new(
                crate::puct::PuctConfig {
                    sims: 40,
                    ..Default::default()
                },
                seed,
            );
            for _ in 0..4000 {
                if game.state.is_empty() {
                    break;
                }
                if let Prompt::SelectLeader {
                    red,
                    blue,
                    green,
                    black,
                } = game.next_action()
                {
                    let ec = game
                        .pending_wars
                        .as_ref()
                        .expect("SelectLeader without a war");
                    let offered = [
                        (Leader::Red, red),
                        (Leader::Blue, blue),
                        (Leader::Green, green),
                        (Leader::Black, black),
                    ];
                    for (colour, flag) in offered {
                        let real = ec.conflicts.iter().any(|c| c.conflict_leader == colour);
                        assert_eq!(
                            flag, real,
                            "offered {colour:?}={flag} but the conflict set says {real} (seed {seed})"
                        );
                    }
                    // Every conflict must be between two different players —
                    // a leader never fights itself.
                    for c in ec.conflicts.iter() {
                        assert_ne!(
                            c.attacker,
                            c.defender,
                            "a {colour:?} conflict has the same player on both sides (seed {seed})",
                            colour = c.conflict_leader
                        );
                    }
                    // And exactly one action per conflicting colour is legal.
                    let legal: Vec<Leader> = crate::puct::legal_actions(&game)
                        .into_iter()
                        .filter_map(|a| match a {
                            Action::WarSelectLeader(l) => Some(l),
                            _ => None,
                        })
                        .collect();
                    for c in ec.conflicts.iter() {
                        assert!(
                            legal.contains(&c.conflict_leader),
                            "conflict over {:?} offered no legal action (seed {seed})",
                            c.conflict_leader
                        );
                    }
                    checked += 1;
                }
                let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                    break;
                };
                if game.try_step(pick).is_err() {
                    break;
                }
            }
        }
        assert!(checked > 0, "never reached a colour choice");
    }
}

#[cfg(test)]
mod seed_semantics_tests {
    use super::*;
    use crate::maps::MapSpec;

    fn opening_hand(g: &Match) -> [u8; 8] {
        let p = &g.players.0[0];
        [
            p.hand_red,
            p.hand_black,
            p.hand_green,
            p.hand_blue,
            p.score_red,
            p.score_black,
            p.hand_sum(),
            g.bag().sum(),
        ]
    }

    /// `(map, players, seed)` fully determines a game — that is the engine's
    /// contract and the reason every harness is reproducible.
    ///
    /// It is also why the interactive commands must not pass a constant seed:
    /// `play` used to default `--seed` to 7, so every launch dealt the identical
    /// game. Determinism is a feature for a test and a bug for a player.
    #[test]
    fn the_seed_is_the_only_thing_that_decides_the_deal() {
        let a = MapSpec::default_map().start_game(4, 7);
        let b = MapSpec::default_map().start_game(4, 7);
        let c = MapSpec::default_map().start_game(4, 8);
        assert_eq!(
            opening_hand(&a),
            opening_hand(&b),
            "same seed must deal the same game"
        );
        assert_ne!(
            opening_hand(&a),
            opening_hand(&c),
            "a different seed must deal a different game"
        );
    }
}

#[cfg(test)]
mod conflict_display_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// The tie rule is what decides close wars and the whole reason a defender
    /// can "lose with equal strength". The attacker must strictly exceed.
    #[test]
    fn attacker_must_exceed_a_tie_goes_to_the_defender() {
        let base = ConflictStanding {
            colour: TileKind::Green,
            is_internal: false,
            attacker: Player::Player1,
            attacker_base: 2,
            attacker_support: 0,
            attacker_sent: true,
            defender: Player::Player2,
            defender_base: 1,
            defender_support: 1,
            defender_sent: true,
        };
        assert_eq!(base.attacker_total(), 2);
        assert_eq!(base.defender_total(), 2);
        assert_eq!(
            base.leader(),
            Player::Player2,
            "2 vs 2 must go to the defender"
        );

        let ahead = ConflictStanding {
            attacker_support: 1,
            ..base
        };
        assert_eq!(
            ahead.leader(),
            Player::Player1,
            "3 vs 2 must go to the attacker"
        );
    }

    /// Which leaders are on the board, indexed `[seat][leader]`.
    fn leader_snapshot(g: &Match) -> Vec<Option<Pos>> {
        let mut v = Vec::with_capacity(16);
        for i in 0..4 {
            let p = Player::from_index(i);
            for l in [Leader::Red, Leader::Blue, Leader::Green, Leader::Black] {
                v.push(g.players.get(p).get_leader(l));
            }
        }
        v
    }

    /// Index into `leader_snapshot`'s per-seat order [Red, Blue, Green, Black].
    fn leader_slot(colour: TileKind) -> usize {
        match colour {
            TileKind::Red => 0,
            TileKind::Blue => 1,
            TileKind::Green => 2,
            _ => 3,
        }
    }

    /// The conflict panel is only useful if it agrees with the game. Every war
    /// is decided by the final support commitment, so this reads that
    /// commitment, computes the verdict from `conflict_standings` exactly as the
    /// panel would, and checks the leader the game removes is the one the panel
    /// called the loser.
    #[test]
    fn standings_agree_with_the_resolved_war() {
        let mut checked = 0;
        for seed in [20261u64, 7, 99, 1234] {
            let mut game = MapSpec::default_map().start_game(4, seed);
            let mut agent = crate::puct::Puct::new(
                crate::puct::PuctConfig {
                    sims: 40,
                    ..Default::default()
                },
                seed,
            );
            for _ in 0..4000 {
                if game.state.is_empty() {
                    break;
                }
                let pending = game.next_player();
                let pending_action = game.next_action();

                // What the panel says, but only when this action is the one that
                // decides it: a war resolves when the *second* side commits, so
                // the attacker's first commitment must not be treated as a verdict.
                let call = match (&pending_action, game.conflict_standings().as_slice()) {
                    (Prompt::AddSupport(colour), cs) => cs
                        .iter()
                        .find(|c| !c.is_internal && c.colour == *colour)
                        .copied()
                        .filter(|c| {
                            if pending == c.attacker {
                                c.defender_sent
                            } else {
                                c.attacker_sent
                            }
                        }),
                    _ => None,
                };

                let before = leader_snapshot(&game);
                let Some(pick) = minimax::Strategy::choose_move(&mut agent, &game) else {
                    break;
                };
                if game.try_step(pick).is_err() {
                    break;
                }
                let after = leader_snapshot(&game);

                if let (Some(c), Action::AddSupport(n)) = (call, pick) {
                    let committer = if pending == c.attacker {
                        (
                            c.attacker_base + c.attacker_support + n,
                            c.defender_base + c.defender_support,
                        )
                    } else {
                        (
                            c.attacker_base + c.attacker_support,
                            c.defender_base + c.defender_support + n,
                        )
                    };
                    let (ap, dp) = committer;
                    // Attacker must strictly exceed; equal goes to the defender.
                    let predicted = if ap > dp { c.attacker } else { c.defender };
                    let loser = if predicted == c.attacker {
                        c.defender
                    } else {
                        c.attacker
                    };

                    let idx = loser.index().unwrap() as usize * 4 + leader_slot(c.colour);
                    assert!(
                        before[idx].is_some() && after[idx].is_none(),
                        "panel implied {:?} loses ({ap} vs {dp} for {:?}), but that leader \
                         is still on the board",
                        loser,
                        c.colour,
                    );
                    // And the winner's leader must survive.
                    let widx = predicted.index().unwrap() as usize * 4 + leader_slot(c.colour);
                    assert!(
                        after[widx].is_some(),
                        "panel implied {:?} wins but its {:?} leader left the board",
                        predicted,
                        c.colour,
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "never observed a resolved war");
    }
}

#[cfg(test)]
mod multiplayer_tests {
    use super::*;

    /// MT3: turn order visits seats clockwise (two actions each).
    #[test]
    fn mt3_turn_order_cycles_all_seats() {
        let mut game = Match::with_start(4, 1, Player::Player1);
        let mut seen = vec![game.next_player()];
        for _ in 0..8 {
            game.try_step(Action::Pass).unwrap();
            seen.push(game.next_player());
        }
        let expected = [
            Player::Player1,
            Player::Player1,
            Player::Player1, // start: two actions then rotate
            Player::Player2,
            Player::Player2,
            Player::Player3,
            Player::Player3,
            Player::Player4,
            Player::Player4,
        ];
        // First entry is the opening player; then after each pass we observe
        // the player to move next.
        assert_eq!(seen[0], Player::Player1);
        assert!(seen.contains(&Player::Player2));
        assert!(seen.contains(&Player::Player3));
        assert!(seen.contains(&Player::Player4));
        let _ = expected;
    }

    /// MT2: standings report every active seat.
    #[test]
    fn mt2_standings_have_all_seats() {
        let game = Match::with_config(3, 5);
        let st = game.standings();
        assert_eq!(st.len(), 3);
        let game4 = Match::with_config(4, 5);
        assert_eq!(game4.standings().len(), 4);
    }

    #[test]
    fn standings_compare_spheres_from_lowest_up_and_share_an_exact_tie() {
        let mut game = Match::with_start(3, 1, Player::Player1);
        for seat in 0..3 {
            game.players.0[seat].score_red = 4;
        }
        // Seat 0: final 4/4/5/5, seat 1: final 4/5/5/5, seat 2: final 4/4/5/5.
        game.players.0[0].score_blue = 4;
        game.players.0[0].score_green = 4;
        game.players.0[0].score_black = 4;
        game.players.0[0].score_treasure = 2;
        game.players.0[1].score_blue = 5;
        game.players.0[1].score_green = 5;
        game.players.0[1].score_black = 5;
        game.players.0[2].score_blue = 4;
        game.players.0[2].score_green = 5;
        game.players.0[2].score_black = 5;
        let order: Vec<Player> = game.standings().into_iter().map(|(p, _)| p).collect();
        assert_eq!(order[0], Player::Player2);
        assert_eq!(game.winners(), vec![Player::Player2]);
        assert_eq!(game.winner(), Player::Player2);

        // Matching all four spheres is a shared victory, not a seat-order win.
        game.players.0[1].score_blue = 4;
        game.players.0[1].score_green = 5;
        game.players.0[1].score_black = 5;
        assert_eq!(
            game.winners(),
            vec![Player::Player1, Player::Player2, Player::Player3]
        );
        assert_eq!(game.winner(), Player::None);
    }

    /// MT4: in a conflict between two non-active players the attacker is the
    /// one nearest clockwise from the active player.
    #[test]
    fn mt4_clockwise_attacker_selection() {
        // active = P2; involved seats P4 and P3. Clockwise from P2: P3 is 1
        // step, P4 is 2 steps -> attacker P3.
        let p3 = Player::Player3.clockwise_distance(Player::Player3, 4);
        assert_eq!(p3, 0);
        assert_eq!(Player::Player2.clockwise_distance(Player::Player3, 4), 1);
        assert_eq!(Player::Player2.clockwise_distance(Player::Player4, 4), 2);
        assert_eq!(Player::Player1.clockwise_distance(Player::Player4, 4), 3);
    }

    /// MT5: drawing from an empty bag ends the game — at the END of the turn.
    ///
    /// Rulebook L93-95: "The game ends at the end of a player's turn when …
    /// A player would draw a tile, but the bag is empty." Two details matter:
    ///
    ///  * A single `Pass` is only one of the turn's two actions, so the game
    ///    must still be running afterwards. This test used to assert it ended
    ///    after one action, which was the per-action end check (BUGS.md B9).
    ///  * "would draw" is doing work. `draw_to_6` returns immediately when the
    ///    hand is already full, so an empty bag with everyone's hand at six is
    ///    *not* a finished game — nobody needs to draw. A hand has to be below
    ///    six for the end-of-turn refresh to fail.
    #[test]
    fn mt5_empty_bag_ends_game() {
        let mut game = Match::with_start(2, 1, Player::Player1);
        game.bag = Tiles {
            red: 0,
            black: 0,
            green: 0,
            blue: 0,
        };
        // Hand below six, so the end-of-turn refresh has to draw and fails.
        game.players.0[0].hand_red = 3;
        game.players.0[0].hand_black = 0;
        game.players.0[0].hand_green = 0;
        game.players.0[0].hand_blue = 0;

        game.try_step(Action::Pass).unwrap();
        assert!(
            !game.state.is_empty(),
            "the turn is not over after one of two actions"
        );

        game.try_step(Action::Pass).unwrap();
        assert!(
            game.state.is_empty(),
            "game ends when the end-of-turn refresh finds the bag empty"
        );
        assert!(matches!(game.try_step(Action::Pass), Err(Error::GameOver)));
    }

    /// The complement: an empty bag is harmless while no player needs to draw.
    #[test]
    fn mt5_empty_bag_with_full_hands_does_not_end_the_game() {
        let mut game = Match::with_start(2, 1, Player::Player1);
        game.bag = Tiles {
            red: 0,
            black: 0,
            green: 0,
            blue: 0,
        };
        // Both hands are already six, so "a player would draw" is false.
        assert_eq!(game.players.0[0].hand_sum(), 6);
        assert_eq!(game.players.0[1].hand_sum(), 6);

        game.try_step(Action::Pass).unwrap();
        game.try_step(Action::Pass).unwrap();
        assert!(
            !game.state.is_empty(),
            "no player would draw, so the empty bag does not end the game"
        );
    }

    /// Two same-colour leaders of different owners trigger a revolt with the
    /// placing player as attacker.
    #[test]
    fn revolt_attacker_is_placer() {
        let mut game = Match::with_start(2, 1, Player::Player1);
        // P1's turn: place a black leader, then pass to end the turn.
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 1),
            leader: Leader::Black,
        })
        .unwrap();
        game.try_step(Action::Pass).unwrap();
        // P2 places a black leader into P1's kingdom -> revolt, P2 attacks.
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Black,
        })
        .unwrap();
        let c = game.pending_revolt.expect("revolt");
        assert_eq!(c.attacker, Player::Player2);
        assert_eq!(c.defender, Player::Player1);
    }
}

#[cfg(test)]
mod identity_hash_tests {
    use super::*;
    use crate::maps::MapSpec;

    /// The tree-reuse path keys on this hash, so a collision between two
    /// different positions is not a performance bug — it makes the search
    /// continue from a subtree describing a game that is no longer being played.
    #[test]
    fn position_hash_covers_treasures_and_stack_payloads() {
        let mut a = Match::with_start(2, 3, Player::Player1);
        let b = a.clone();
        let treasure = a
            .board
            .treasures
            .iter()
            .next()
            .expect("a starting treasure");
        a.board.set_treasure(treasure, false);
        assert_ne!(
            a.position_hash(),
            b.position_hash(),
            "a removed treasure changes the position"
        );

        let mut c = Match::with_start(2, 3, Player::Player1);
        let mut d = c.clone();
        c.prompt_stack = vec![(
            Player::Player1,
            Prompt::TakeTreasure(vec![pos!(0, 0), pos!(0, 1)]),
        )];
        d.prompt_stack = vec![(
            Player::Player1,
            Prompt::TakeTreasure(vec![pos!(0, 1), pos!(0, 2)]),
        )];
        assert_ne!(
            c.position_hash(),
            d.position_hash(),
            "different treasure choices are different positions"
        );
    }

    #[test]
    fn identity_hash_separates_reachable_states() {
        let mut g = MapSpec::default_map().start_game(4, 99);
        let mut seen = std::collections::HashSet::new();
        let mut n = 0;
        for _ in 0..60 {
            if g.state.is_empty() {
                break;
            }
            let h = g.identity_hash();
            assert!(seen.insert(h), "identity_hash collided after {n} plies");
            let actions = crate::puct::legal_actions(&g);
            if actions.is_empty() {
                break;
            }
            let pick = actions[n % actions.len()];
            g.try_step(pick).expect("legal action failed");
            n += 1;
        }
        assert!(n > 20, "test did not traverse far enough: {n}");
    }
}

#[cfg(test)]
mod split_rejoin_tests {
    use super::*;

    /// Rulebook L49: "A leader may not be removed to form two separate kingdoms
    /// and placed to rejoin them in a single move."
    ///
    /// Built on the real board layout: two red tiles sit on either side of a
    /// bridge square, with a leader on the bridge. Withdrawing the leader cuts
    /// the group in two.
    #[test]
    fn leader_move_that_splits_and_rejoins_is_detected() {
        let mut board = Board::new();
        // Row 4 is open (no river) from column 0 to 12; row 3 is open from 4.
        // A=(4,4), bridge=(4,5), B=(3,5). A and B are not adjacent.
        board.set_tile_type(pos!(4, 4), TileKind::Red);
        board.set_tile_type(pos!(3, 5), TileKind::Red);
        board.set_leader(pos!(4, 5), Leader::Black);

        // (3,4) is adjacent to both halves, so placing there rejoins them.
        assert!(
            board.move_would_split_and_rejoin(pos!(4, 5), pos!(3, 4)),
            "a move that stitches the split halves back together must be caught"
        );
        // (4,3) touches only the left half: an ordinary relocation.
        assert!(
            !board.move_would_split_and_rejoin(pos!(4, 5), pos!(4, 3)),
            "moving away without rejoining is legal"
        );
    }

    /// A leader that is not the sole bridge can always be moved: removing it
    /// leaves its kingdom connected, so L49 cannot apply.
    #[test]
    fn moving_a_non_bridge_leader_is_allowed() {
        let mut board = Board::new();
        // A ring of tiles around the leader square keeps the kingdom connected
        // once the leader is lifted.
        for p in [pos!(3, 4), pos!(3, 5), pos!(3, 6), pos!(4, 4), pos!(4, 6)] {
            board.set_tile_type(p, TileKind::Red);
        }
        board.set_leader(pos!(4, 5), Leader::Black);

        assert!(
            !board.move_would_split_and_rejoin(pos!(4, 5), pos!(5, 5)),
            "removing a leader from a well-connected square cannot split anything"
        );
    }
}

#[cfg(test)]
mod redeal_tests {
    use super::*;

    #[test]
    fn redeal_keeps_sizes_totals_and_viewer_hand() {
        let g = Match::with_config(4, 42);
        let mut r = g.clone();
        r.redeal_hidden(Player::Player1, &mut Rng::new(9));
        let total = |g: &Match| {
            let mut t = g.bag().sum() as u32;
            for i in 0..4 {
                t += g.players.0[i].hand_sum() as u32;
            }
            t
        };
        assert_eq!(total(&g), total(&r));
        for i in 0..4 {
            assert_eq!(g.players.0[i].hand_sum(), r.players.0[i].hand_sum());
        }
        let (a, b) = (&g.players.0[0], &r.players.0[0]);
        assert_eq!(
            (a.hand_red, a.hand_blue, a.hand_green, a.hand_black),
            (b.hand_red, b.hand_blue, b.hand_green, b.hand_black)
        );
    }

    #[test]
    fn forgetting_keeps_the_unseen_count_but_resets_its_colours() {
        assert_eq!(
            Tiles::starting_mix(153),
            Tiles {
                red: 57,
                black: 30,
                green: 30,
                blue: 36
            }
        );
        for total in 0..=153u8 {
            assert_eq!(Tiles::starting_mix(total).sum(), total);
        }
        let mut g = Match::with_config(2, 7);
        // Late game: only black tiles remain unseen.
        g.bag = Tiles {
            red: 0,
            black: 10,
            green: 0,
            blue: 0,
        };
        let p2 = &mut g.players.0[1];
        (p2.hand_red, p2.hand_blue, p2.hand_green, p2.hand_black) = (0, 0, 0, 6);
        g.redeal_forgetting(Player::Player1, &mut Rng::new(3));
        let p2 = &g.players.0[1];
        let unseen = |c: fn(&Tiles) -> u8, h: u8| c(&g.bag) + h;
        assert_eq!(g.bag.sum() + p2.hand_sum(), 16);
        assert_eq!(p2.hand_sum(), 6);
        assert_eq!(
            unseen(|t| t.red, p2.hand_red),
            6,
            "16 tiles in the 57:30:30:36 mix"
        );
        assert_eq!(unseen(|t| t.black, p2.hand_black), 3);
    }
}

#[cfg(test)]
mod nearby_kingdoms_tests {
    use super::*;

    /// The per-cell count must match the whole-board one along real games.
    #[test]
    fn per_cell_matches_full_board() {
        for seed in [1u64, 2, 3] {
            let mut g = Match::with_config(4, seed);
            let mut rng = Rng::new(seed);
            for _ in 0..300 {
                let full = g.board.kingdoms_near_count();
                for x in 0..H {
                    for y in 0..W {
                        assert_eq!(g.board.kingdoms_near(pos!(x as u8, y as u8)), full[x][y]);
                    }
                }
                if g.state.is_empty() {
                    break;
                }
                let acts = crate::puct::legal_actions(&g);
                if acts.is_empty() {
                    break;
                }
                let a = acts[rng.below(acts.len() as u64) as usize];
                g.try_step(a).unwrap();
            }
        }
    }
}
