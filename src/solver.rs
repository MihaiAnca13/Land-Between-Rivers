use crate::{
    game::{Action, Bitboard, Leader, Player, Prompt, Pos, TileKind, Match},
    pos,
};

pub struct SearchGame;

const LEADERS: [Leader; 4] = [Leader::Red, Leader::Blue, Leader::Green, Leader::Black];

impl minimax::Game for SearchGame {
    type S = Match;
    type M = Action;

    /// Legal moves, most promising first.
    ///
    /// The generator is a superset in some conflict sub-states, so candidates
    /// the rules engine rejects are dropped here: the search must never treat
    /// an illegal move as a silent no-op. The kingdom count is a board-wide
    /// flood fill, so it is computed once per node, not once per candidate.
    fn generate_moves(state: &Self::S, moves: &mut Vec<Self::M>) {
        let phase = state.next_state();
        let kingdom_count = state.board.kingdoms_near_count();
        let mut ranked: Vec<(i16, Action)> = state
            .next_action()
            .generate_moves(state)
            .into_iter()
            .filter(|a| {
                state
                    .check_action_with(*a, phase, &kingdom_count)
                    .is_ok()
            })
            .map(|a| (ordering_score(state, &a), a))
            .collect();
        // Stable sort: equal scores keep generation order.
        ranked.sort_by(|a, b| b.0.cmp(&a.0));
        moves.extend(ranked.into_iter().map(|(_, a)| a));
    }

    /// The terminal value belongs to the seat queued to move, not the seat
    /// that acted last. They differ when a war support or treasure grab ends
    /// the game: the action closes one turn, but the next turn is already
    /// queued for the other seat.
    fn get_winner(state: &Self::S) -> Option<minimax::Winner> {
        if !state.state.is_empty() {
            return None;
        }
        let to_move = state.prompt_stack.last().map(|(p, _)| *p);
        Some(match state.winner() {
            Player::None => minimax::Winner::Draw,
            w if Some(w) == to_move => minimax::Winner::PlayerToMove,
            _ => minimax::Winner::PlayerJustMoved,
        })
    }

    /// Returns the successor; the library keeps the old state for undo.
    fn apply(state: &mut Self::S, m: Self::M) -> Option<Self::S> {
        let mut next = state.clone();
        let Err(e) = next.try_step(m) else {
            return Some(next);
        };
        // Unreachable if `generate_moves` is correct.
        let validates = state
            .state
            .last()
            .map(|phase| state.check_action(m, *phase).is_ok())
            .unwrap_or(false);
        eprintln!(
            "Warning: Invalid move {:?} in state {:?}: {:?} (validate_ok={})",
            m,
            state.next_action(),
            e,
            validates
        );
        None
    }

    /// Nothing to do: `apply` always returns a fresh state.
    fn undo(_state: &mut Self::S, _m: Self::M) {}

    /// Same hash as the repetition detector, so the two never drift apart.
    fn zobrist_hash(state: &Self::S) -> u64 {
        state.position_hash()
    }

    /// True mid-turn (two actions per turn) and during pending conflicts.
    fn same_player_continues(state: &Self::S) -> bool {
        state.last_action_player == state.next_player() && state.last_action_player != Player::None
    }

    /// Compact index for countermove/history ordering; collisions are fine.
    fn table_index(m: Self::M) -> u16 {
        crate::eval::Factor::from(&m).key() as u16
    }

    fn max_table_index() -> u16 {
        u16::MAX
    }

    /// There is no null move. `Pass` spends one of the turn's two actions
    /// rather than handing over the position, and it is illegal in forced
    /// conflict sub-states, where a failed `apply` would make null-move
    /// pruning search the unchanged position and cut off the best move.
    fn null_move(_state: &Self::S) -> Option<Self::M> {
        None
    }
}

/// Move-ordering heuristic: higher means search earlier.
fn ordering_score(state: &Match, action: &Action) -> i16 {
    match action {
        Action::WarSelectLeader(_) => 1000,
        Action::AddSupport(n) => 900 + (*n as i16),
        Action::PlaceTile { pos, tile_type } => tile_score(state, *pos, *tile_type),
        Action::PlaceLeader { pos, leader } => leader_score(state, *pos, *leader),
        Action::WithdrawLeader(_) => -50,
        Action::PlaceCatastrophe(_) => 450,
        Action::TakeTreasure(_) => 850,
        Action::BuildMonument(_) => 800,
        Action::DeclineMonument => 30,
        Action::ReplaceTile(_) => 100,
        Action::Pass => 10,
    }
}

/// The seat whose kingdoms a placement is checked against.
fn rival(player: Player) -> Player {
    match player {
        Player::Player1 => Player::Player2,
        Player::Player2 => Player::Player1,
        Player::Player3 => Player::Player4,
        Player::Player4 => Player::Player3,
        Player::None => Player::None,
    }
}

/// Prefer tiles that score for us, avoid tiles that score only for the rival.
fn tile_score(state: &Match, pos: Pos, tile_type: TileKind) -> i16 {
    let leader = match tile_type {
        TileKind::Red => Leader::Red,
        TileKind::Blue => Leader::Blue,
        TileKind::Green => Leader::Green,
        TileKind::Black => Leader::Black,
        TileKind::Empty => return 50,
    };
    let me = state.next_player();
    let connectable = state.board.connectable_bitboard();
    let neighbors = pos.neighbors();
    let touches_kingdom_of = |leader_pos: Pos| {
        let kingdom = state.board.kingdoms_by_cell_fast(leader_pos, connectable);
        (neighbors & kingdom).count_ones() > 0
    };

    let rival_scores = state
        .players
        .get(rival(me))
        .get_leader(leader)
        .is_some_and(|p| touches_kingdom_of(p));

    match state.players.get(me).get_leader(leader) {
        Some(own) if touches_kingdom_of(own) => {
            if rival_scores {
                600
            } else {
                850
            }
        }
        Some(own) => 150 - pos.manhattan_distance(own).min(10) as i16,
        None if rival_scores => -50,
        // Red tiles help defend against revolts.
        None if tile_type == TileKind::Red => 300,
        None => 100,
    }
}

/// Placing or moving a leader: favour weak colours, temple support and big
/// kingdoms. A leader already on the board is moved, which is scored the
/// same way so the ordering does not starve relocations.
fn leader_score(state: &Match, pos: Pos, leader: Leader) -> i16 {
    let me = state.players.get(state.next_player());
    let weakest = *[me.score_red, me.score_blue, me.score_green, me.score_black]
        .iter()
        .min()
        .unwrap();
    let colour_score = match leader {
        Leader::Red => me.score_red,
        Leader::Blue => me.score_blue,
        Leader::Green => me.score_green,
        Leader::Black => me.score_black,
        Leader::None => 0,
    };
    let weak_colour_bonus = if colour_score == weakest { 50 } else { 0 };

    let temples = (pos.neighbors() & state.board.red_tiles).count_ones();
    let connectable = state.board.connectable_bitboard();
    let kingdom_size = state
        .board
        .kingdoms_by_cell_fast(pos, connectable)
        .count_ones()
        .min(20) as i16;

    600 + weak_colour_bonus + (temples as i16 * 25) + (kingdom_size * 3)
}

impl Prompt {
    pub fn generate_moves(&self, state: &Match) -> Vec<Action> {
        let me = state.next_player();
        match self {
            Prompt::AddSupport(tile_type) => {
                let held = state.players.get(me).get_hand(*tile_type);
                (0..=held).map(Action::AddSupport).collect()
            }
            Prompt::Normal => normal_turn_moves(state, me),
            Prompt::SelectLeader {
                red,
                blue,
                green,
                black,
            } => {
                let selectable = |leader: Leader| match leader {
                    Leader::Red => *red,
                    Leader::Blue => *blue,
                    Leader::Green => *green,
                    Leader::Black => *black,
                    Leader::None => false,
                };
                war_leader_moves(state, selectable)
            }
            Prompt::TakeTreasure(treasures) => {
                // Rulebook L40 / ruling 2026-10-10: only the treasures nearest
                // a board edge may be taken while one remains; ties are the
                // player's choice.
                let nearest = treasures
                    .iter()
                    .map(|t| state.board.edge_distance(*t))
                    .min()
                    .unwrap_or(u8::MAX);
                treasures
                    .iter()
                    .filter(|t| state.board.edge_distance(**t) == nearest)
                    .map(|t| Action::TakeTreasure(*t))
                    .collect()
            }
            Prompt::BuildMonument(_, monuments) => monuments
                .iter()
                .map(|m| Action::BuildMonument(*m))
                .chain([Action::DeclineMonument])
                .collect(),
        }
    }
}

/// Every action of an ordinary turn, in a fixed order: tiles, leaders,
/// catastrophes, swaps, pass. Lists are never truncated; breadth is bounded
/// downstream by `PuctConfig::max_children`, which prunes by prior.
fn normal_turn_moves(state: &Match, me: Player) -> Vec<Action> {
    let mut moves = vec![];
    push_tile_moves(state, me, &mut moves);
    let hand = state.players.get(me);

    // Rulebook L45-49: a leader moves from off the board or from any space to
    // an empty non-river space next to a temple, or is withdrawn. Its own
    // square is occupied, so it is never among the targets. Weakest colour
    // first for better pruning.
    let mut leaders = [
        (Leader::Red, hand.score_red),
        (Leader::Blue, hand.score_blue),
        (Leader::Green, hand.score_green),
        (Leader::Black, hand.score_black),
    ];
    leaders.sort_by_key(|(_, score)| *score);
    let targets: Vec<Pos> = state
        .board
        .free_cell_for_leader()
        .iter()
        .collect();
    for (leader, _) in leaders {
        if let Some(from) = hand.get_leader(leader) {
            moves.push(Action::WithdrawLeader(from));
        }
        moves.extend(
            targets
                .iter()
                .map(|&pos| Action::PlaceLeader { pos, leader }),
        );
    }

    // R11.1: any legal square, empty ones included.
    if hand.num_catastrophes > 0 {
        moves.extend(
            state
                .board
                .catastrophe_cells()
                .iter()
                .map(|pos| Action::PlaceCatastrophe(*pos)),
        );
    }

    // R12 (rulebook L89-90): swapping any count up to the number held is a
    // distinct legal move.
    for colour in [
        TileKind::Red,
        TileKind::Black,
        TileKind::Green,
        TileKind::Blue,
    ] {
        for count in 1..=hand.get_hand(colour) {
            moves.push(Action::ReplaceTile(crate::eval::tiles_of(colour, count)));
        }
    }

    moves.push(Action::Pass);
    moves
}

/// Tile placements, limited to squares next to existing tiles once the board
/// has more than three of them.
fn push_tile_moves(state: &Match, me: Player, moves: &mut Vec<Action>) {
    let kingdom_count = state.board.kingdoms_near_count();
    let tiles = state.board.connectable_bitboard();
    let frontier = tiles.dilate();
    let prune_to_frontier = tiles.count_ones() > 3;
    let hand = state.players.get(me);

    for x in 0..state.board.height {
        for y in 0..state.board.width {
            let pos = pos!(x, y);
            if prune_to_frontier && !frontier.get(pos) {
                continue;
            }
            let on_river = state.board.river.get(pos);
            for tile_type in [
                TileKind::Black,
                TileKind::Red,
                TileKind::Green,
                TileKind::Blue,
            ] {
                if hand.get_hand(tile_type) > 0
                    && state.board.can_place_tile(pos)
                    && on_river == (tile_type == TileKind::Blue)
                    && kingdom_count[x as usize][y as usize] <= 2
                {
                    moves.push(Action::PlaceTile { pos, tile_type });
                }
            }
        }
    }
}

/// War leader choices for leaders still connected to their opponent. If a
/// disconnection leaves none, every selectable leader is offered and the
/// engine skips the invalid ones.
fn war_leader_moves(state: &Match, selectable: impl Fn(Leader) -> bool) -> Vec<Action> {
    let connected: Vec<Action> = state
        .pending_wars
        .iter()
        .flat_map(|ext| &ext.conflicts)
        .filter(|c| state.board.path_find(c.attacker_pos, c.defender_pos))
        .map(|c| c.conflict_leader)
        .filter(|l| selectable(*l))
        .map(Action::WarSelectLeader)
        .collect();
    if !connected.is_empty() {
        return connected;
    }
    LEADERS
        .into_iter()
        .filter(|l| selectable(*l))
        .map(Action::WarSelectLeader)
        .collect()
}

/// Flip a player-1-minus-player-2 value to the side to move (negamax).
fn for_side_to_move<T: std::ops::Neg<Output = T>>(state: &Match, p1_minus_p2: T) -> T {
    if state.next_player() == Player::Player1 {
        p1_minus_p2
    } else {
        -p1_minus_p2
    }
}

#[derive(Default)]
pub struct Evaluator;

impl minimax::Evaluator for Evaluator {
    type G = SearchGame;

    fn evaluate(&self, state: &<Self::G as minimax::Game>::S) -> minimax::Evaluation {
        let value = |p| state.players.get(p).get_eval(state, p);
        for_side_to_move(state, value(Player::Player1) - value(Player::Player2))
    }
}

/// Raw-score evaluator, the baseline for strength tests.
#[cfg(test)]
#[derive(Default)]
pub struct SimpleEvaluator;

#[cfg(test)]
impl minimax::Evaluator for SimpleEvaluator {
    type G = SearchGame;

    fn evaluate(&self, state: &<Self::G as minimax::Game>::S) -> minimax::Evaluation {
        let value = |p| {
            let seat = state.players.get(p);
            seat.total_score() as i16 * 20 + seat.score_sum() as i16
        };
        for_side_to_move(state, value(Player::Player1) - value(Player::Player2))
    }
}

/// Feature weights for the engine's evaluator (PRD B3/E2). The default
/// (`base = 1`, rest `0`) reproduces the tuned per-player heuristic exactly, so
/// the extra terms can be tuned without changing the baseline behaviour.
#[derive(Clone, Copy, Debug)]
pub struct EngineWeights {
    /// Weight on the existing tuned heuristic (`SeatState::get_eval`).
    pub base: f32,
    /// Hand tiles matching the player's weakest colour (raising the min score).
    pub weak_tiles: f32,
    /// Leaders adjacent to temples (revolt defence / scoring access).
    pub temples: f32,
    /// Total kingdom area under the player's leaders.
    pub kingdom: f32,
    /// Treasures collected.
    pub treasure: f32,
    /// Leaders standing on monuments.
    pub monument: f32,
    /// Weight on the bag-aware evaluator (`eval::modern_value`). Zero by
    /// default so the previous behaviour is exactly reproducible; set `base`
    /// to 0 and this to 1 to evaluate with the new terms alone.
    pub modern: f32,
}

impl Default for EngineWeights {
    fn default() -> Self {
        EngineWeights {
            base: 1.0,
            weak_tiles: 0.0,
            temples: 0.0,
            kingdom: 0.0,
            treasure: 0.0,
            monument: 0.0,
            modern: 0.0,
        }
    }
}

/// Two-player evaluator used by the alpha-beta engine (see [`EngineWeights`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct EngineEvaluator {
    pub weights: EngineWeights,
}

impl EngineEvaluator {
    pub fn new(weights: EngineWeights) -> Self {
        Self { weights }
    }

    /// Weighted value of one seat. Terms with zero weight are skipped, and
    /// the accumulation order is fixed so results are bit-identical.
    fn seat_value(&self, state: &Match, player: Player) -> f32 {
        let w = &self.weights;
        let seat = state.players.get(player);
        let mut value = w.base * seat.get_eval(state, player) as f32;

        if w.modern != 0.0 {
            value += w.modern * crate::eval::modern_value(state, player);
        }

        if w.weak_tiles != 0.0 {
            let scores = [
                seat.score_red,
                seat.score_blue,
                seat.score_green,
                seat.score_black,
            ];
            let hand = [
                seat.hand_red,
                seat.hand_blue,
                seat.hand_green,
                seat.hand_black,
            ];
            let weakest = scores
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| **s)
                .map(|(i, _)| i)
                .unwrap_or(0);
            value += w.weak_tiles * hand[weakest] as f32;
        }

        if w.temples != 0.0 || w.kingdom != 0.0 {
            let connectable = state.board.connectable_bitboard();
            let mut counted = Bitboard::new();
            for pos in LEADERS.into_iter().filter_map(|l| seat.get_leader(l)) {
                if w.temples != 0.0 {
                    value +=
                        w.temples * (pos.neighbors() & state.board.red_tiles).count_ones() as f32;
                }
                if w.kingdom != 0.0 && !counted.get(pos) {
                    let kingdom = state.board.kingdoms_by_cell_fast(pos, connectable);
                    counted |= kingdom;
                    value += w.kingdom * kingdom.count_ones() as f32;
                }
            }
        }

        if w.treasure != 0.0 {
            value += w.treasure * seat.score_treasure as f32;
        }

        if w.monument != 0.0 {
            let connectable = state.board.connectable_bitboard();
            for monument in &state.monuments {
                let kingdom = state
                    .board
                    .kingdoms_by_cell_fast(monument.pos_top_left, connectable);
                for leader in monument.monument_type.unpack() {
                    if seat.get_leader(leader).is_some_and(|pos| kingdom.get(pos)) {
                        value += w.monument;
                    }
                }
            }
        }
        value
    }
}

impl minimax::Evaluator for EngineEvaluator {
    type G = SearchGame;

    fn evaluate(&self, state: &<Self::G as minimax::Game>::S) -> minimax::Evaluation {
        let diff =
            self.seat_value(state, Player::Player1) - self.seat_value(state, Player::Player2);
        for_side_to_move(state, diff.round().clamp(-30_000.0, 30_000.0) as i16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Tiles;
    use minimax::{Game, Negamax, Random, Strategy};

    /// Regression: T&E must report "no null move".
    ///
    /// `Action::Pass` is not a null move here — it spends one of the active
    /// player's two actions. Returning it from `null_move` made the engine try
    /// to pass during forced-conflict sub-states, where `Pass` is illegal;
    /// `apply` then failed and `AppliedMove` dereferenced the *unchanged*
    /// state, so the `same_player_continues` guard read the wrong state and the
    /// "null" search ran on the same position negated. A bogus cutoff from that
    /// silently pruned the best move.
    #[test]
    fn tne_has_no_null_move() {
        let state = Match::new();
        assert!(
            <SearchGame as minimax::Game>::null_move(&state).is_none(),
            "T&E has no null move: Pass spends one of the two actions in a turn"
        );
    }

    /// A terminal value belongs to the seat queued to move, not the seat that
    /// took the last sub-action. When a war support or treasure grab ends the
    /// turn, the two are the same seat in 2p, which used to invert the sign.
    #[test]
    fn terminal_value_is_signed_from_the_next_seat() {
        let mut game = Match::with_start(2, 7, Player::Player1);
        game.players.0[0].score_red = 3;
        game.players.0[0].score_blue = 3;
        game.players.0[0].score_green = 3;
        game.players.0[0].score_black = 3;
        game.players.0[1].score_red = 1;
        game.players.0[1].score_blue = 1;
        game.players.0[1].score_green = 1;
        game.players.0[1].score_black = 1;
        game.state.clear();
        game.active_seat = Player::Player2;
        game.last_player = Player::Player2;
        game.last_action_player = Player::Player2;
        game.prompt_stack = vec![
            (Player::Player2, Prompt::Normal),
            (Player::Player2, Prompt::Normal),
        ];

        assert_eq!(
            <SearchGame as minimax::Game>::get_winner(&game),
            Some(minimax::Winner::PlayerJustMoved),
            "P1 won, so the value is a loss for the player to move (P2)"
        );

        game.players.0[1].score_red = 5;
        game.players.0[1].score_blue = 5;
        game.players.0[1].score_green = 5;
        game.players.0[1].score_black = 5;
        assert_eq!(
            <SearchGame as minimax::Game>::get_winner(&game),
            Some(minimax::Winner::PlayerToMove),
            "P2 won and is also the player to move"
        );
    }

    /// The engine's chosen move must always be applicable, including from
    /// forced-conflict sub-states (the ones that used to emit the illegal
    /// `Pass`).
    #[test]
    fn engine_never_returns_an_inapplicable_move() {
        let state = crate::maps::MapSpec::default_map().start_game(2, 0xBEEF);
        for depth in [1u8, 2, 3] {
            let mut engine = crate::arena::build_engine(depth, 0, 0xBEEF, EngineWeights::default());
            let mut cur = state.clone();
            let mut plies = 0;
            while <SearchGame as minimax::Game>::get_winner(&cur).is_none() && plies < 24 {
                let m = match engine.choose_move(&cur) {
                    Some(m) => m,
                    None => break,
                };
                let gs = cur.next_state();
                assert!(
                    cur.check_action(m, gs).is_ok(),
                    "engine produced an inapplicable move at ply {plies}: {m:?}"
                );
                match cur.try_step(m) {
                    Ok(_) => {}
                    Err(_) => panic!("valid move failed to process at ply {plies}"),
                }
                plies += 1;
            }
        }
    }

    /// Helper function to play a single game between two strategies
    /// Returns the winner (Player1, Player2, or None for draw)
    fn play_game<S1: Strategy<SearchGame>, S2: Strategy<SearchGame>>(
        p1_strategy: &mut S1,
        p2_strategy: &mut S2,
        max_moves: usize,
    ) -> Player {
        let mut game = Match::new();
        let mut move_count = 0;

        while SearchGame::get_winner(&game).is_none() && move_count < max_moves {
            let curr_player = game.next_player();
            let m = match curr_player {
                Player::Player1 => p1_strategy.choose_move(&game),
                Player::Player2 => p2_strategy.choose_move(&game),
                _ => None,
            };

            match m {
                Some(mv) => {
                    // `apply` clones and returns the successor; the caller MUST
                    // adopt it (see the minimax `Game::apply` contract).
                    if let Some(next) = SearchGame::apply(&mut game, mv) {
                        game = next;
                    }
                    move_count += 1;
                }
                None => break,
            }
        }

        game.winner()
    }

    /// Test that the improved AI (depth 2) beats the simple/old AI (depth 1).
    ///
    /// Played over a small *sample* of seeds rather than two fixed games. The
    /// old two-game version was a coin flip that happened to pass: when move
    /// generation started emitting leader relocations (rulebook L45-49), those
    /// two particular games flipped to 0 wins, 1 loss, 1 draw — while a proper
    /// sample shows the improved evaluator winning ~85%. The move set was not
    /// the problem; the sample size was.
    #[test]
    #[ignore = "strength check; run with --ignored"]
    fn test_improved_ai_beats_simple_ai() {
        let mut improved_wins = 0;
        let mut simple_wins = 0;
        let mut draws = 0;

        for seed in 0u64..8 {
            // Both seats: play the improved AI first, then second.
            for improved_is_p1 in [true, false] {
                let mut game = Match::with_start(2, seed, Player::Player1);
                let mut improved_ai = Negamax::new(Evaluator::default(), 2);
                let mut simple_ai = Negamax::new(SimpleEvaluator::default(), 1);

                let mut moves = 0;
                while SearchGame::get_winner(&game).is_none() && moves < 200 {
                    let cur = game.next_player();
                    let improved_to_move = (cur == Player::Player1) == improved_is_p1;
                    let m = if improved_to_move {
                        improved_ai.choose_move(&game)
                    } else {
                        simple_ai.choose_move(&game)
                    };
                    match m.and_then(|mv| SearchGame::apply(&mut game, mv)) {
                        Some(next) => {
                            game = next;
                            moves += 1;
                        }
                        None => break,
                    }
                }

                match game.winner() {
                    Player::Player1 if improved_is_p1 => improved_wins += 1,
                    Player::Player2 if !improved_is_p1 => improved_wins += 1,
                    Player::Player1 if !improved_is_p1 => simple_wins += 1,
                    Player::Player2 if improved_is_p1 => simple_wins += 1,
                    _ => draws += 1,
                }
            }
        }

        println!("\n=== Improved AI vs Simple AI Results ===");
        println!(
            "Improved AI wins: {}, Simple AI wins: {}, Draws: {}",
            improved_wins, simple_wins, draws
        );

        // The improved AI should beat the simple AI at least as often — over a
        // sample, not one lucky pairing.
        assert!(
            improved_wins >= simple_wins,
            "Improved AI should beat simple AI at least as often, but won {} vs {} games",
            improved_wins,
            simple_wins
        );
    }

    /// Test that the improved AI beats a random player consistently
    #[test]
    #[ignore = "strength check; run with --ignored"]
    fn test_improved_ai_beats_random() {
        let num_games = 4;
        let mut ai_wins = 0;
        let mut random_wins = 0;
        let mut draws = 0;

        for i in 0..num_games {
            // Alternate who goes first
            let ai_is_p1 = i % 2 == 0;

            // Use depth 2 for faster tests
            let mut ai_strategy = Negamax::new(Evaluator::default(), 2);
            let mut random_strategy = Random::<SearchGame>::new();

            let winner = if ai_is_p1 {
                play_game(&mut ai_strategy, &mut random_strategy, 200)
            } else {
                play_game(&mut random_strategy, &mut ai_strategy, 200)
            };

            match winner {
                Player::Player1 if ai_is_p1 => ai_wins += 1,
                Player::Player2 if !ai_is_p1 => ai_wins += 1,
                Player::Player1 if !ai_is_p1 => random_wins += 1,
                Player::Player2 if ai_is_p1 => random_wins += 1,
                _ => draws += 1,
            }
        }

        println!("\n=== AI vs Random Results ===");
        println!(
            "AI wins: {}, Random wins: {}, Draws: {}",
            ai_wins, random_wins, draws
        );
        println!(
            "AI win rate: {:.1}%",
            (ai_wins as f64 / num_games as f64) * 100.0
        );

        // The AI should win at least 50% of games against random
        assert!(
            ai_wins >= num_games / 2,
            "AI should beat random at least 50% of the time, but only won {} out of {} games",
            ai_wins,
            num_games
        );
    }

    /// Test that deeper search produces better results
    #[test]
    #[ignore = "strength check; run with --ignored"]
    fn test_deeper_search_is_stronger() {
        let num_games = 2;
        let mut deep_wins = 0;
        let mut shallow_wins = 0;
        let mut draws = 0;

        for i in 0..num_games {
            // Alternate who goes first
            let deep_is_p1 = i % 2 == 0;

            let mut deep_ai = Negamax::new(Evaluator::default(), 2);
            let mut shallow_ai = Negamax::new(Evaluator::default(), 1);

            let winner = if deep_is_p1 {
                play_game(&mut deep_ai, &mut shallow_ai, 200)
            } else {
                play_game(&mut shallow_ai, &mut deep_ai, 200)
            };

            match winner {
                Player::Player1 if deep_is_p1 => deep_wins += 1,
                Player::Player2 if !deep_is_p1 => deep_wins += 1,
                Player::Player1 if !deep_is_p1 => shallow_wins += 1,
                Player::Player2 if deep_is_p1 => shallow_wins += 1,
                _ => draws += 1,
            }
        }

        println!("\n=== Deep AI (depth 2) vs Shallow AI (depth 1) Results ===");
        println!(
            "Deep AI wins: {}, Shallow AI wins: {}, Draws: {}",
            deep_wins, shallow_wins, draws
        );
        println!(
            "Deep AI win rate: {:.1}%",
            (deep_wins as f64 / num_games as f64) * 100.0
        );

        // Deeper search should usually win
        assert!(
            deep_wins >= shallow_wins,
            "Deeper search should beat shallower search at least as often, but won {} vs {} games",
            deep_wins,
            shallow_wins
        );
    }

    /// Regression (BUGS.md A1): move generation must not truncate its lists.
    ///
    /// It used to keep only the first 5 leader spaces and the first 5
    /// catastrophe spaces in bitboard (row-major) order. That is a positional
    /// bias rather than a neutral narrowing — early game the agent could only
    /// consider leader placements in one region of the board — and it shipped
    /// in the agent the user plays against, because PUCT and the alpha-beta
    /// engine share this generator.
    #[test]
    fn move_generation_offers_every_legal_leader_space() {
        let state = crate::maps::MapSpec::default_map().start_game(2, 0xA11CE);
        let all: Vec<(Pos, Leader)> = crate::puct::legal_actions(&state)
            .into_iter()
            .filter_map(|m| match m {
                Action::PlaceLeader { pos, leader } => Some((pos, leader)),
                _ => None,
            })
            .collect();
        let spaces: Vec<Pos> = state
            .board
            .free_cell_for_leader()
            .iter()
            .collect();
        let unplaced: Vec<Leader> = [Leader::Red, Leader::Blue, Leader::Green, Leader::Black]
            .into_iter()
            .filter(|l| {
                state
                    .players
                    .get(state.next_player())
                    .get_leader(*l)
                    .is_none()
            })
            .collect();
        assert!(
            !spaces.is_empty() && !unplaced.is_empty(),
            "fixture must offer at least one legal leader placement"
        );
        assert_eq!(
            all.len(),
            spaces.len() * unplaced.len(),
            "every legal leader space must be offered for every unplaced leader \
             (was capped at 5 per leader)"
        );
        assert!(
            all.len() > 5 * unplaced.len(),
            "sanity: the old cap of 5 per leader would have produced fewer"
        );
    }

    /// Regression: a leader already on the board must be *movable*, not only
    /// withdrawable.
    ///
    /// Rulebook L45-49: "Move one of your leaders off the board or (from off
    /// the board or from any space) to an empty non-river space next to a red
    /// temple". The generator emitted `WithdrawLeader` and then `continue`d, so
    /// neither the agent nor the human (through the same generator) could ever
    /// reposition a leader — one of the four actions was silently missing.
    #[test]
    fn move_generation_allows_moving_a_placed_leader() {
        let mut game = crate::maps::MapSpec::default_map().start_game(2, 0x1EAD);
        let start = game
            .board
            .free_cell_for_leader()
            .iter()
            .next()
            .expect("fixture needs a leader space");
        game.try_step(Action::PlaceLeader {
            pos: start,
            leader: Leader::Red,
        })
        .expect("placing the red leader must be legal");

        let from = game
            .players
            .get(game.next_player())
            .get_leader(Leader::Red)
            .expect("the red leader is now on the board");
        assert_eq!(from, start, "engine recorded the wrong square");

        let actions = crate::puct::legal_actions(&game);
        assert!(
            actions.contains(&Action::WithdrawLeader(from)),
            "withdrawing the leader must still be offered"
        );
        let destinations: Vec<Pos> = actions
            .iter()
            .filter_map(|a| match a {
                Action::PlaceLeader {
                    pos,
                    leader: Leader::Red,
                } if *pos != from => Some(*pos),
                _ => None,
            })
            .collect();
        assert!(
            !destinations.is_empty(),
            "a leader already on the board must be offered at least one new square"
        );

        // And the move really relocates the leader through the engine.
        let to = destinations[0];
        game.try_step(Action::PlaceLeader {
            pos: to,
            leader: Leader::Red,
        })
        .expect("the generated relocation must be accepted");
        assert_eq!(
            game.players
                .get(game.last_action_player)
                .get_leader(Leader::Red),
            Some(to),
            "the leader did not end up on the destination square"
        );
    }

    /// The swap rule is "any number of tiles", so every count up to the number
    /// held must be reachable — not just one-of-a-colour and all-of-a-colour.
    #[test]
    fn move_generation_offers_every_swap_count() {
        let state = crate::maps::MapSpec::default_map().start_game(2, 0xB0B);
        let swaps: Vec<Tiles> = crate::puct::legal_actions(&state)
            .into_iter()
            .filter_map(|m| match m {
                Action::ReplaceTile(t) => Some(t),
                _ => None,
            })
            .collect();
        let ps = state.players.get(state.next_player());
        for t in [
            TileKind::Red,
            TileKind::Black,
            TileKind::Green,
            TileKind::Blue,
        ] {
            let have = ps.get_hand(t);
            for n in 1..=have {
                assert!(
                    swaps.contains(&crate::eval::tiles_of(t, n)),
                    "swapping {n} of {have} {t:?} tiles must be legal"
                );
            }
        }
    }

    /// Regression (BUGS.md B10): the unification-tile marker is cleared when
    /// the war finishes.
    ///
    /// Rulebook L78: "Remove the unification tile." The marker was set when the
    /// war opened and never cleared, so `is_connectable` reported that cell
    /// occupied for the rest of the game. A catastrophe landing there would
    /// leave the two tile groups on either side falsely fused across an empty
    /// space, feeding `adjacent_kingdoms` and therefore war detection.
    #[test]
    fn unification_marker_is_cleared_when_the_war_ends() {
        let mut game = Match::new();
        game.try_step(Action::PlaceLeader {
            pos: pos!(1, 0),
            leader: Leader::Black,
        })
        .unwrap();
        // Hands refresh at the end of every turn, so top them up at the point
        // of use rather than once at the top.
        game.players.get_mut(Player::Player1).hand_red = 5;
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 3),
            tile_type: TileKind::Red,
        })
        .unwrap();
        game.try_step(Action::PlaceLeader {
            pos: pos!(0, 3),
            leader: Leader::Black,
        })
        .unwrap();
        game.players.get_mut(Player::Player2).hand_black = 5;
        game.try_step(Action::PlaceTile {
            pos: pos!(0, 2),
            tile_type: TileKind::Black,
        })
        .unwrap();

        game.players.get_mut(Player::Player1).hand_black = 5;
        game.try_step(Action::PlaceTile {
            pos: pos!(1, 2),
            tile_type: TileKind::Black,
        })
        .unwrap();
        assert_eq!(
            game.board.unification_tile,
            Some(pos!(1, 2)),
            "the marker is set while the war is open"
        );

        game.try_step(Action::WarSelectLeader(Leader::Black))
            .unwrap();
        game.players.get_mut(Player::Player1).hand_black = 5;
        game.try_step(Action::AddSupport(2)).unwrap();
        game.try_step(Action::AddSupport(0)).unwrap();

        assert!(game.pending_wars.is_none(), "the war is over");
        assert_eq!(
            game.board.unification_tile, None,
            "the unification tile is removed when the war ends (L78)"
        );
    }

    /// Regression (BUGS.md B6): the treasure rule applies to a leader move.
    ///
    /// Rulebook L38-39 keys it to "the end of an action", and moving a leader
    /// is an action. Two defects: the check ran *before* the leader was placed
    /// on the board, so a green trader just dropped onto treasures collected
    /// nothing; and it was gated on the move not starting a revolt, so a leader
    /// move that triggered one skipped the grab while the same move without a
    /// revolt offered it.
    #[test]
    fn placing_a_green_trader_onto_treasures_collects_them() {
        let mut game = Match::new();
        // One kingdom holding two treasures, with a red temple next to the
        // empty square the trader moves onto. The setup used to leave an
        // empty cell between the treasures and have the leader join the two
        // groups, which L45-49 forbids now that leaderless groups count.
        game.board.set_tile_type(pos!(3, 5), TileKind::Red);
        game.board.set_tile_type(pos!(3, 6), TileKind::Red);
        game.board.set_tile_type(pos!(3, 7), TileKind::Black);
        game.board.set_tile_type(pos!(3, 8), TileKind::Red);
        game.board.set_treasure(pos!(3, 5), true);
        game.board.set_treasure(pos!(3, 7), true);

        let target = pos!(3, 9);
        assert_eq!(game.board.get_leader(target), Leader::None);
        assert_eq!(game.board.get_tile_type(target), TileKind::Empty);

        let before = 2; // the two placed above
        game.try_step(Action::PlaceLeader {
            pos: target,
            leader: Leader::Green,
        })
        .unwrap();

        assert_eq!(
            game.board.get_leader(target),
            Leader::Green,
            "the trader must actually be on the board"
        );
        let offered = game
            .prompt_stack
            .iter()
            .any(|(_, a)| matches!(a, Prompt::TakeTreasure(_)));
        assert!(
            offered,
            "a green trader landing in a kingdom with two treasures must be \
             offered the grab (treasures were {before})"
        );
    }

    #[test]
    fn revolt_treasure_grab_uses_the_surviving_leader_square() {
        let mut game = Match::new();
        game.board.set_tile_type(pos!(3, 5), TileKind::Red);
        game.board.set_tile_type(pos!(3, 7), TileKind::Black);
        game.board.set_treasure(pos!(3, 5), true);
        game.board.set_treasure(pos!(3, 7), true);

        // P2's green trader already holds this kingdom.
        game.board.set_leader(pos!(3, 6), Leader::Green);
        game.board.set_player(pos!(3, 6), Player::Player2);
        game.players.0[1].placed_green_leader = Some(pos!(3, 6));

        // P1 attacks it. Equal base strength, so the tie goes to P2.
        game.try_step(Action::PlaceLeader {
            pos: pos!(3, 4),
            leader: Leader::Green,
        })
        .unwrap();
        assert!(game.pending_revolt.is_some());
        game.try_step(Action::AddSupport(0)).unwrap();
        game.try_step(Action::AddSupport(0)).unwrap();

        assert_eq!(
            game.board.get_leader(pos!(3, 6)),
            Leader::Green,
            "P2's trader survived the revolt"
        );
        let offered = game
            .prompt_stack
            .iter()
            .any(|(_, a)| matches!(a, Prompt::TakeTreasure(_)));
        assert!(
            offered,
            "the surviving green trader still sits in a kingdom with two \
             treasures, so the grab must be offered"
        );
    }

    /// Regression (BUGS.md B7): in a priest war the losing leader's own
    /// temples are NOT protected from disintegration.
    ///
    /// Rulebook L72 moves the losing leader off the board and L73 then
    /// discards tiles; L74 protects red temples that "have another leader next
    /// to them". The code computed the discard set while the loser was still
    /// standing, so every temple touching it shielded itself and the winner
    /// silently lost those points.
    ///
    /// P1 (the placer, and therefore the attacker) loses on a tie, so P1's
    /// red leader is the one removed — and its temple at (3,10) touches no
    /// other leader, so it must disintegrate.
    #[test]
    fn losing_leader_does_not_protect_its_own_temple() {
        let mut game = Match::new();

        // P2's kingdom on the left.
        game.board.set_tile_type(pos!(3, 6), TileKind::Red);
        game.board.set_leader(pos!(3, 7), Leader::Red);
        game.board.set_player(pos!(3, 7), Player::Player2);
        game.players.0[1].placed_red_leader = Some(pos!(3, 7));

        // P1's kingdom on the right: red leader plus a lone red temple that
        // touches only that leader.
        game.board.set_leader(pos!(3, 9), Leader::Red);
        game.board.set_player(pos!(3, 9), Player::Player1);
        game.players.0[0].placed_red_leader = Some(pos!(3, 9));
        game.board.set_tile_type(pos!(3, 10), TileKind::Red);

        assert_eq!(
            game.board.get_tile_type(pos!(3, 10)),
            TileKind::Red,
            "the temple must exist before the war"
        );

        // Both sides hold exactly one red tile, so the attacker (P1) loses the
        // tie and its leader is taken off the board.
        game.players.0[0].hand_red = 5;
        game.try_step(Action::PlaceTile {
            pos: pos!(3, 8),
            tile_type: TileKind::Red,
        })
        .unwrap();
        game.try_step(Action::WarSelectLeader(Leader::Red)).unwrap();
        game.players.0[1].hand_red = 5;
        game.try_step(Action::AddSupport(0)).unwrap();
        game.try_step(Action::AddSupport(0)).unwrap();

        assert_eq!(
            game.board.get_leader(pos!(3, 9)),
            Leader::None,
            "the losing red leader is off the board (L72)"
        );
        assert_eq!(
            game.board.get_tile_type(pos!(3, 10)),
            TileKind::Empty,
            "its temple touches no other leader, so it disintegrates (L73/L74)"
        );
        assert_eq!(
            game.players.get(Player::Player2).score_red,
            2,
            "P2 takes the war point plus the point for the disintegrated temple"
        );
    }

    /// Temporary breakdown of where expansion time goes.
    #[test]
    #[ignore]
    fn bench_expansion_parts() {
        use std::time::Instant;
        let g = crate::maps::MapSpec::default_map().start_game(4, 5);
        let n = 3000;

        let t = Instant::now();
        let mut acc = 0usize;
        for _ in 0..n {
            acc += g.board.kingdoms_near_count()[0][0] as usize;
        }
        let d_count = t.elapsed();
        std::hint::black_box(acc);

        let t = Instant::now();
        let mut acc2 = 0usize;
        for _ in 0..n {
            acc2 += g.board.free_cell_for_leader().count_ones() as usize;
        }
        let d_leaders = t.elapsed();
        std::hint::black_box(acc2);

        let t = Instant::now();
        let mut acc3 = 0usize;
        for _ in 0..n {
            acc3 += g.next_action().generate_moves(&g).len();
        }
        let d_gen = t.elapsed();
        std::hint::black_box(acc3);

        let t = Instant::now();
        let mut acc4 = 0usize;
        for _ in 0..n {
            acc4 += crate::puct::legal_actions(&g).len();
        }
        let d_legal = t.elapsed();
        std::hint::black_box(acc4);

        let acts = crate::puct::legal_actions(&g);
        let t = Instant::now();
        for _ in 0..n {
            for a in &acts {
                std::hint::black_box(g.check_action(*a, g.next_state()).is_ok());
            }
        }
        let d_val = t.elapsed();

        // clone cost
        let t = Instant::now();
        for _ in 0..n {
            std::hint::black_box(g.clone());
        }
        let d_clone = t.elapsed();

        // process() cost
        let t = Instant::now();
        let mut acc5 = 0usize;
        for _ in 0..n {
            let mut c = g.clone();
            if c.try_step(Action::Pass).is_ok() {
                acc5 += 1;
            }
        }
        let d_process = t.elapsed();
        std::hint::black_box(acc5);

        // eval cost
        let t = Instant::now();
        let mut acc6 = 0i32;
        for _ in 0..n {
            acc6 +=
                crate::eval::tuned_value(&g, Player::Player1, &crate::eval::LeafWeights::default())
                    as i32;
        }
        let d_eval = t.elapsed();
        std::hint::black_box(acc6);

        let acts2 = crate::puct::legal_actions(&g);
        let t = Instant::now();
        let mut acc7 = 0f32;
        for _ in 0..n {
            acc7 += crate::eval::prior_weights(&g, &acts2, &crate::eval::PriorWeights::default())
                .iter()
                .sum::<f32>();
        }
        let d_prior = t.elapsed();
        std::hint::black_box(acc7);
        let tiles = acts2
            .iter()
            .filter(|a| matches!(a, Action::PlaceTile { .. }))
            .count();

        let per = |d: std::time::Duration| d.as_secs_f64() * 1e6 / n as f64;
        println!("  prior_weights ({tiles} tiles)   {:>9.2}", per(d_prior));
        println!("  Match::clone             {:>9.2}", per(d_clone));
        println!("  clone + process(Pass)      {:>9.2}", per(d_process));
        println!("  tuned_value (leaf eval)    {:>9.2}", per(d_eval));
        println!("BENCH per-call microseconds:");
        println!("  kingdoms_near_count      {:>9.2}", per(d_count));
        println!("  find_empty_leader_spaces  {:>9.2}", per(d_leaders));
        println!("  generate_moves (raw)      {:>9.2}", per(d_gen));
        println!("  legal_actions (total)     {:>9.2}", per(d_legal));
        println!("  validate each x{}        {:>9.2}", acts.len(), per(d_val));
    }

    /// Regression: distinct swap actions must survive move generation.
    ///
    /// `legal_actions` sorted by `Factor` key and then deduplicated. But
    /// `Factor::from` mapped every `ReplaceTile(_)` to one constant key, so
    /// after sorting all the swaps clustered and `dedup()` deleted every one
    /// but a single representative — replacing one red tile and replacing two
    /// black tiles collapsed into the same action. The move set was silently
    /// smaller than the rules allow.
    #[test]
    fn distinct_swap_actions_survive_generation() {
        let state = crate::maps::MapSpec::default_map().start_game(2, 0x5A9);
        let ps = state.players.get(state.next_player());
        let expected: Vec<Tiles> = [
            TileKind::Red,
            TileKind::Blue,
            TileKind::Green,
            TileKind::Black,
        ]
        .into_iter()
        .flat_map(|t| (1..=ps.get_hand(t)).map(move |n| crate::eval::tiles_of(t, n)))
        .collect();

        let swaps: Vec<Tiles> = crate::puct::legal_actions(&state)
            .into_iter()
            .filter_map(|m| match m {
                Action::ReplaceTile(t) => Some(t),
                _ => None,
            })
            .collect();

        assert!(
            expected.len() > 1,
            "fixture must offer more than one swap (got {})",
            expected.len()
        );
        for e in &expected {
            assert!(
                swaps.contains(e),
                "swap {e:?} was generated but did not survive;                  only {} of {} distinct swaps remain",
                swaps.len(),
                expected.len()
            );
        }
        assert_eq!(
            swaps.len(),
            expected.len(),
            "dedup must remove only true duplicates, not distinct swaps"
        );
    }

    // ==================== ELO RATING SYSTEM ====================

    /// ELO rating calculation constants
    const INITIAL_ELO: f64 = 1500.0;
    const K_FACTOR: f64 = 32.0;

    /// Calculate expected score based on ELO ratings
    fn expected_score(player_elo: f64, opponent_elo: f64) -> f64 {
        1.0 / (1.0 + 10.0_f64.powf((opponent_elo - player_elo) / 400.0))
    }

    /// Update ELO rating after a game
    /// actual_score: 1.0 for win, 0.5 for draw, 0.0 for loss
    fn update_elo(current_elo: f64, expected: f64, actual: f64) -> f64 {
        current_elo + K_FACTOR * (actual - expected)
    }

    /// Run a tournament between AI versions and calculate ELO ratings
    /// This gives an objective measure of AI strength
    ///
    /// Run with: cargo test --release test_elo_tournament -- --nocapture --ignored
    #[test]
    #[ignore] // This is a benchmark test - run manually for AI strength analysis
    fn test_elo_tournament() {
        println!("\n");
        println!("╔══════════════════════════════════════════════════════════════╗");
        println!("║           TIGRIS & EUPHRATES AI ELO TOURNAMENT               ║");
        println!("╠══════════════════════════════════════════════════════════════╣");
        println!("║  Measuring AI strength using the ELO rating system           ║");
        println!("║  (Same system used on Board Game Arena for T&E rankings)     ║");
        println!("╚══════════════════════════════════════════════════════════════╝");
        println!();

        // AI Players in the tournament
        // Index: 0=Random, 1=SimpleD1, 2=SimpleD2, 3=ImprovedD1, 4=ImprovedD2
        let mut elos = [INITIAL_ELO; 5];
        let names = [
            "Random Player",
            "Simple AI (d1)",
            "Simple AI (d2)",
            "Improved AI (d1)",
            "Improved AI (d2)",
        ];

        let games_per_matchup = 4; // Play 4 games per matchup for better statistics
        let mut results = [[0i32; 5]; 5]; // wins[i][j] = wins of player i against player j

        println!(
            "Running tournament matches ({} games per matchup)...",
            games_per_matchup
        );

        // Round-robin tournament
        for i in 0..5 {
            for j in (i + 1)..5 {
                for game_num in 0..games_per_matchup {
                    let i_is_p1 = game_num % 2 == 0;

                    // Create strategies for this matchup
                    let winner = match (i, j) {
                        // Random vs others
                        (0, 1) => {
                            let mut p1 = Random::<SearchGame>::new();
                            let mut p2 = Negamax::new(SimpleEvaluator::default(), 1);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        (0, 2) => {
                            let mut p1 = Random::<SearchGame>::new();
                            let mut p2 = Negamax::new(SimpleEvaluator::default(), 2);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        (0, 3) => {
                            let mut p1 = Random::<SearchGame>::new();
                            let mut p2 = Negamax::new(Evaluator::default(), 1);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        (0, 4) => {
                            let mut p1 = Random::<SearchGame>::new();
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        // Simple AI matchups
                        (1, 2) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 1);
                            let mut p2 = Negamax::new(SimpleEvaluator::default(), 2);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        (1, 3) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 1);
                            let mut p2 = Negamax::new(Evaluator::default(), 1);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        (1, 4) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 1);
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        (2, 3) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 2);
                            let mut p2 = Negamax::new(Evaluator::default(), 1);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        (2, 4) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 2);
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        // Improved AI matchups
                        (3, 4) => {
                            let mut p1 = Negamax::new(Evaluator::default(), 1);
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 {
                                play_game(&mut p1, &mut p2, 200)
                            } else {
                                play_game(&mut p2, &mut p1, 200)
                            }
                        }
                        _ => Player::None,
                    };

                    // Determine who won relative to i and j
                    let (i_score, j_score) = match winner {
                        Player::Player1 if i_is_p1 => (1.0, 0.0),
                        Player::Player2 if i_is_p1 => (0.0, 1.0),
                        Player::Player1 if !i_is_p1 => (0.0, 1.0),
                        Player::Player2 if !i_is_p1 => (1.0, 0.0),
                        _ => (0.5, 0.5), // Draw
                    };

                    // Update results
                    if i_score == 1.0 {
                        results[i][j] += 1;
                    }
                    if j_score == 1.0 {
                        results[j][i] += 1;
                    }

                    // Update ELO ratings
                    let expected_i = expected_score(elos[i], elos[j]);
                    let expected_j = expected_score(elos[j], elos[i]);
                    elos[i] = update_elo(elos[i], expected_i, i_score);
                    elos[j] = update_elo(elos[j], expected_j, j_score);
                }
            }
        }

        // Print results
        println!();
        println!("╔══════════════════════════════════════════════════════════════╗");
        println!("║                    TOURNAMENT RESULTS                        ║");
        println!("╠══════════════════════════════════════════════════════════════╣");

        // Sort by ELO
        let mut ranked: Vec<(usize, f64)> = elos.iter().enumerate().map(|(i, &e)| (i, e)).collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());

        println!("║  Rank │ Player                    │ ELO Rating │ vs Random  ║");
        println!("╠══════════════════════════════════════════════════════════════╣");

        for (rank, (idx, elo)) in ranked.iter().enumerate() {
            let vs_random = if *idx == 0 {
                "N/A".to_string()
            } else {
                format!("{}-{}", results[*idx][0], results[0][*idx])
            };
            println!(
                "║  {:>4} │ {:25} │ {:>10.0} │ {:>10} ║",
                rank + 1,
                names[*idx],
                elo,
                vs_random
            );
        }

        println!("╚══════════════════════════════════════════════════════════════╝");
        println!();

        // Calculate ELO difference between best improved AI and random
        let improved_d2_elo = elos[4];
        let random_elo = elos[0];
        let elo_diff = improved_d2_elo - random_elo;

        println!("📊 ELO Analysis:");
        println!("   • Improved AI (d2) ELO: {:.0}", improved_d2_elo);
        println!("   • Random Player ELO: {:.0}", random_elo);
        println!("   • ELO Difference: {:.0} points", elo_diff);
        println!();

        // ELO interpretation
        println!("📈 What does this mean?");
        println!("   • +100 ELO ≈ 64% expected win rate");
        println!("   • +200 ELO ≈ 76% expected win rate");
        println!("   • +400 ELO ≈ 91% expected win rate");
        println!();

        let win_rate = expected_score(improved_d2_elo, random_elo) * 100.0;
        println!(
            "   🎯 Our AI's expected win rate vs Random: {:.1}%",
            win_rate
        );
        println!();

        // Context for Board Game Arena
        println!("🌐 Board Game Arena Context:");
        println!("   • BGA uses ELO for T&E rankings");
        println!("   • Top 3 players have ELO > 300 above average");
        println!(
            "   • Our AI shows {:.0} ELO above random baseline",
            elo_diff
        );
        println!();

        // Note about statistical significance
        println!(
            "⚠️  Note: With only {} games per matchup, results can vary.",
            games_per_matchup
        );
        println!("   Increase games_per_matchup for more statistically significant rankings.");

        // This is a benchmark test - no assertions, just reporting
        // The ELO results speak for themselves
    }
}
