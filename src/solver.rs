use crate::{game::{Action, Leader, Player, PlayerAction, TnEGame, H, W, TileType, Pos}, pos};
use once_cell::sync::Lazy;

pub struct TigrisAndEuphrates;

// Zobrist hash constants for leader positions
static LEADER_HASHES: Lazy<[[[u64; 4]; W]; H]> = Lazy::new(|| {
    use std::hash::{Hash, Hasher};
    use std::collections::hash_map::DefaultHasher;
    
    let mut hashes = [[[0u64; 4]; W]; H];
    for x in 0..H {
        for y in 0..W {
            for leader in 0..4 {
                let mut hasher = DefaultHasher::new();
                (x, y, leader, "leader").hash(&mut hasher);
                hashes[x][y][leader] = hasher.finish();
            }
        }
    }
    hashes
});

static PLAYER_TURN_HASH: Lazy<u64> = Lazy::new(|| {
    use std::hash::{Hash, Hasher};
    use std::collections::hash_map::DefaultHasher;
    let mut hasher = DefaultHasher::new();
    "player_turn".hash(&mut hasher);
    hasher.finish()
});

fn mix_hash(h: &mut u64, x: u64) {
    *h ^= x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    *h = h.rotate_left(27).wrapping_mul(0x94D0_49BB_1331_11EB);
    *h ^= *h >> 31;
}

/// Hash the full game state (all 64-bit words of every bitboard, plus leader
/// owners/hands and the side to move). Using only `low_u64()` collapsed the
/// top rows and caused spurious repetition detection.
fn compute_zobrist_hash(state: &TnEGame) -> u64 {
    let mut h: u64 = 0x9E37_79B9_7F4A_7C15;

    for bb in [
        &state.board.red_tiles,
        &state.board.blue_tiles,
        &state.board.green_tiles,
        &state.board.black_tiles,
        &state.board.catastrophes,
        &state.board.monuments,
        &state.board.leader_red,
        &state.board.leader_blue,
        &state.board.leader_green,
        &state.board.leader_black,
    ] {
        for &w in bb.0 .0.iter() {
            mix_hash(&mut h, w);
        }
    }

    for i in 0..state.num_players as usize {
        let ps = &state.players.0[i];
        for l in [
            ps.placed_red_leader,
            ps.placed_blue_leader,
            ps.placed_green_leader,
            ps.placed_black_leader,
        ] {
            let v = l.map(|p| ((p.x as u64) << 8) | p.y as u64).unwrap_or(u64::MAX);
            mix_hash(&mut h, v);
        }
        let hand = ps.hand_red as u64
            | ((ps.hand_blue as u64) << 8)
            | ((ps.hand_green as u64) << 16)
            | ((ps.hand_black as u64) << 24);
        mix_hash(&mut h, hand);
        mix_hash(&mut h, ps.score_treasure as u64);
    }

    if state.next_player() == Player::Player1 {
        mix_hash(&mut h, 0xABCD_EF01);
    }
    h
}

/// Re-export of the Action type as the move type for external usage
pub type TnEMove = Action;

impl minimax::Game for TigrisAndEuphrates {
    type S = TnEGame;
    type M = Action;  // Action is Copy

    fn generate_moves(state: &Self::S, moves: &mut Vec<Self::M>) {
        let action = state.next_action();
        let raw_moves = action.generate_moves(state);
        
        // Move ordering: prioritize moves that are likely to be good
        // This improves alpha-beta pruning efficiency
        let mut scored_moves: Vec<(i16, Action)> = raw_moves
            .into_iter()
            .map(|a| (score_move(state, &a), a))
            .collect();
        
        // Sort by score descending (highest scored moves first)
        scored_moves.sort_by(|a, b| b.0.cmp(&a.0));
        
        for (_, a) in scored_moves {
            moves.push(a);
        }
    }

    fn get_winner(state: &Self::S) -> Option<minimax::Winner> {
        if state.state.is_empty() {
            match state.winner() {
                Player::None => Some(minimax::Winner::Draw),
                t if t == state.last_player => Some(minimax::Winner::PlayerJustMoved),
                _ => Some(minimax::Winner::PlayerToMove),
            }
        } else {
            None
        }
    }

    fn apply(state: &mut Self::S, m: Self::M) -> Option<Self::S> {
        // Clone the state, apply the move to the clone, and return the new state
        // The minimax library will use this new state and keep the old one for undo
        let mut new_state = state.clone();
        match new_state.process(m) {
            Ok(_) => {
                // Return the new state - minimax will swap it in
                Some(new_state)
            }
            Err(e) => {
                // This shouldn't happen if generate_moves is correct
                eprintln!("Warning: Invalid move {:?} in state {:?}: {:?}", m, state.next_action(), e);
                // Return None to indicate no change (skip this move)
                None
            }
        }
    }

    fn undo(_state: &mut Self::S, _m: Self::M) {
        // Not used when apply returns Some - the library handles state restoration
    }
    
    fn zobrist_hash(state: &Self::S) -> u64 {
        compute_zobrist_hash(state)
    }

    fn same_player_continues(state: &Self::S) -> bool {
        // In T&E, the same player moves again if:
        // 1. It's still their turn (2 actions per turn)
        // 2. They have pending conflict resolution
        // We check by comparing last_action_player with the player whose turn it is
        state.last_action_player == state.next_player() 
            && state.last_action_player != Player::None
    }
}

/// Heuristic scoring for move ordering.
/// Higher scores = more promising moves that should be searched first.
fn score_move(state: &TnEGame, action: &Action) -> i16 {
    match action {
        // Wars/conflicts are game-changing - search these first
        Action::WarSelectLeader(_) => 1000,
        Action::AddSupport(n) => 900 + (*n as i16),
        
        // Tile placements - prioritize tiles that will score points
        Action::PlaceTile { pos, tile_type } => {
            let current_player = state.next_player();
            let opponent = match current_player {
                Player::Player1 => Player::Player2,
                Player::Player2 => Player::Player1,
                Player::Player3 => Player::Player4,
                Player::Player4 => Player::Player3,
                Player::None => Player::None,
            };
            let player_state = state.players.get(current_player);
            let opponent_state = state.players.get(opponent);
            let leader = match tile_type {
                TileType::Red => Leader::Red,
                TileType::Blue => Leader::Blue,
                TileType::Green => Leader::Green,
                TileType::Black => Leader::Black,
                TileType::Empty => return 50,
            };
            
            let connectable = state.board.connectable_bitboard();
            let pos_neighbors = pos.neighbors();
            
            // Check if opponent would score from this tile
            let opponent_scores = if let Some(opp_pos) = opponent_state.get_leader(leader) {
                let opp_kingdom = state.board.find_kingdom_map_fast(opp_pos, connectable);
                (pos_neighbors & opp_kingdom).count_ones() > 0
            } else {
                false
            };
            
            // Check if we have a matching leader on the board
            if let Some(leader_pos) = player_state.get_leader(leader) {
                let leader_kingdom = state.board.find_kingdom_map_fast(leader_pos, connectable);
                
                // Adjacent to leader's kingdom - this tile will score!
                if (pos_neighbors & leader_kingdom).count_ones() > 0 {
                    // We score! But penalize if opponent also scores
                    if opponent_scores { 600 } else { 850 }
                } else {
                    // Tile far from our leader - lower priority
                    let dist = pos.manhattan_distance(leader_pos);
                    150 - dist.min(10) as i16
                }
            } else if opponent_scores {
                // We don't have leader but opponent does - avoid!
                -50
            } else if *tile_type == TileType::Red {
                // Red tiles are useful for revolt defense
                300
            } else {
                // No matching leader - lower priority
                100
            }
        }
        
        // Leader placement - valuable, especially early game
        Action::PlaceLeader { pos, leader } => {
            let current_player = state.next_player();
            let player_state = state.players.get(current_player);
            
            if player_state.get_leader(*leader).is_some() {
                return -100;
            }
            
            // Prioritize placing leaders in colors where we're weak
            let scores = [player_state.score_red, player_state.score_blue, 
                          player_state.score_green, player_state.score_black];
            let min_score = *scores.iter().min().unwrap();
            let our_score = match leader {
                Leader::Red => player_state.score_red,
                Leader::Blue => player_state.score_blue,
                Leader::Green => player_state.score_green,
                Leader::Black => player_state.score_black,
                Leader::None => 0,
            };
            
            // Check revolt defense (nearby red tiles)
            let neighbors = pos.neighbors();
            let nearby_red = (neighbors & state.board.red_tiles).count_ones();
            
            // Check kingdom size - larger kingdoms have more scoring potential
            let connectable = state.board.connectable_bitboard();
            let kingdom = state.board.find_kingdom_map_fast(*pos, connectable);
            let kingdom_size = kingdom.count_ones().min(20) as i16;
            
            // Bonus for weak color leader, good defense, large kingdom
            let weak_color_bonus = if our_score == min_score { 50 } else { 0 };
            
            600 + weak_color_bonus + (nearby_red as i16 * 25) + (kingdom_size * 3)
        }
        
        // Withdrawing leaders is usually bad
        Action::WithdrawLeader(_) => -50,
        
        // Strategic actions
        Action::PlaceCatastrophe(_) => 450,
        Action::TakeTreasure(_) => 850,
        Action::BuildMonument(_) => 800,
        Action::DeclineMonument => 30,
        Action::ReplaceTile(_) => 100,
        Action::Pass => 10,
    }
}

impl PlayerAction {
    pub fn generate_moves(&self, state: &TnEGame) -> Vec<Action> {
        let current_player = state.next_player();
        let mut moves = vec![];

        match self {
            PlayerAction::AddSupport(tile_type) => {
                let max = state.players.get(current_player).get_hand(*tile_type);
                for n in 0..=max {
                    moves.push(Action::AddSupport(n));
                }
            }
            PlayerAction::Normal => {
                // Precompute kingdom count for checking tile placements
                let kingdom_count = state.board.nearby_kingdom_count();
                
                // Only consider tile placements adjacent to existing tiles
                // This dramatically reduces the search space
                let existing_tiles = state.board.connectable_bitboard();
                let adjacent_to_tiles = existing_tiles.dilate();
                
                // find all possible tile placements (pruned to adjacent to existing tiles)
                for x in 0..state.board.height {
                    for y in 0..state.board.width {
                        let pos = pos!(x, y);
                        
                        // Skip positions not adjacent to any existing tiles
                        // (unless the board is nearly empty)
                        if existing_tiles.count_ones() > 3 && !adjacent_to_tiles.get(pos) {
                            continue;
                        }
                        
                        let river = state.board.river.get(pos);
                        for tile_type in [TileType::Black, TileType::Red, TileType::Green, TileType::Blue].into_iter() {
                            if state.players.get(current_player).get_hand(tile_type) > 0
                            && state.board.can_place_tile(pos)
                            && (river == (tile_type == TileType::Blue))
                            && kingdom_count[x as usize][y as usize] <= 2 {
                                moves.push(Action::PlaceTile {
                                    pos,
                                    tile_type,
                                });
                            }
                        }
                    }
                }

                // move leader - only place leaders we don't already have on board
                let player_state = state.players.get(current_player);
                let scores = [
                    (Leader::Red, player_state.score_red),
                    (Leader::Blue, player_state.score_blue),
                    (Leader::Green, player_state.score_green),
                    (Leader::Black, player_state.score_black),
                ];
                
                // Sort leaders by score (weakest first) for better pruning
                let mut sorted_leaders: Vec<_> = scores.iter().collect();
                sorted_leaders.sort_by_key(|(_, score)| *score);
                
                let leader_spaces_bitboard = state.board.find_empty_leader_space_next_to_red();
                let leader_spaces: Vec<Pos> = leader_spaces_bitboard.iter().collect();
                
                // PRUNING: Limit leader placement options aggressively
                // - Only place leaders we don't already have on board
                // - Limit to 5 positions for faster search
                let max_leader_positions = 5.min(leader_spaces.len());
                
                for (leader, _) in sorted_leaders {
                    // Skip if we already have this leader placed
                    if player_state.get_leader(*leader).is_some() {
                        // But allow withdrawal
                        if let Some(pos) = player_state.get_leader(*leader) {
                            moves.push(Action::WithdrawLeader(pos));
                        }
                        continue;
                    }
                    
                    // Only consider limited positions for new leader placement
                    for pos in leader_spaces.iter().take(max_leader_positions) {
                        moves.push(Action::PlaceLeader { pos: *pos, leader: *leader });
                    }
                }

                // Catastrophe placements - these are rare but strategic
                if state.players.get(current_player).num_catastrophes > 0 {
                    let catastrophe_positions = state.board.find_catastrophe_positions();
                    // PRUNING: Limit catastrophe options to 5 most strategic
                    for pos in catastrophe_positions.iter().take(5) {
                        moves.push(Action::PlaceCatastrophe(*pos));
                    }
                }

                // Swap tiles (R12): one swap per held colour plus "all of a
                // colour". Kept small so deep searches stay tractable.
                {
                    let ps = state.players.get(current_player);
                    for t in [TileType::Red, TileType::Black, TileType::Green, TileType::Blue] {
                        let have = ps.get_hand(t);
                        if have > 0 {
                            moves.push(Action::ReplaceTile(crate::eval::tiles_of(t, 1)));
                            if have > 1 {
                                moves.push(Action::ReplaceTile(crate::eval::tiles_of(t, have)));
                            }
                        }
                    }
                }

                moves.push(Action::Pass);
            }
            PlayerAction::SelectLeader {
                red,
                blue,
                green,
                black,
            } => {
                // Get the external conflict to check if leaders are still connected
                let mut any_valid = false;
                if let Some(conflicts) = &state.external_conflict {
                    for conflict in &conflicts.conflicts {
                        // Only generate move if leaders are still connected
                        if state.board.path_find(conflict.attacker_pos, conflict.defender_pos) {
                            let leader = conflict.conflict_leader;
                            match leader {
                                Leader::Red if *red => {
                                    moves.push(Action::WarSelectLeader(Leader::Red));
                                    any_valid = true;
                                }
                                Leader::Blue if *blue => {
                                    moves.push(Action::WarSelectLeader(Leader::Blue));
                                    any_valid = true;
                                }
                                Leader::Green if *green => {
                                    moves.push(Action::WarSelectLeader(Leader::Green));
                                    any_valid = true;
                                }
                                Leader::Black if *black => {
                                    moves.push(Action::WarSelectLeader(Leader::Black));
                                    any_valid = true;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                
                // If no valid moves due to disconnection, generate all options 
                // and let the game handle the invalid ones (they get skipped)
                if !any_valid {
                    if *red { moves.push(Action::WarSelectLeader(Leader::Red)); }
                    if *blue { moves.push(Action::WarSelectLeader(Leader::Blue)); }
                    if *green { moves.push(Action::WarSelectLeader(Leader::Green)); }
                    if *black { moves.push(Action::WarSelectLeader(Leader::Black)); }
                }
            }
            PlayerAction::TakeTreasure(ts) => {
                // Must take border treasures first according to the rules
                let border_treasures: Vec<_> = ts.iter()
                    .filter(|t| crate::game::SPECIAL_BORDER_POSITIONS.get(**t))
                    .collect();
                
                if !border_treasures.is_empty() {
                    // Only generate moves for border treasures
                    for t in border_treasures {
                        moves.push(Action::TakeTreasure(*t));
                    }
                } else {
                    // No border treasures, can take any
                    for t in ts.iter() {
                        moves.push(Action::TakeTreasure(*t));
                    }
                }
            }
            PlayerAction::BuildMonument(_, types) => {
                for t in types {
                    moves.push(Action::BuildMonument(*t));
                }
                // Player can also decline to build a monument
                moves.push(Action::DeclineMonument);
            }
        }

        moves
    }
}

pub struct Evaluator;

impl Default for Evaluator {
    fn default() -> Self {
        Self {}
    }
}

impl minimax::Evaluator for Evaluator {
    type G = TigrisAndEuphrates;

    fn evaluate(&self, state: &<Self::G as minimax::Game>::S) -> minimax::Evaluation {
        let s1 = state.players.get(Player::Player1).get_eval(state);
        let s2 = state.players.get(Player::Player2).get_eval(state);

        // Standard negamax expects: positive = good for player to move
        // Return value from perspective of player to move
        let next = state.next_player();
        if next == Player::Player1 {
            s1 - s2
        } else {
            s2 - s1
        }
    }
}

/// A simple evaluator that only considers the raw score (for testing the old AI)
pub struct SimpleEvaluator;

impl Default for SimpleEvaluator {
    fn default() -> Self {
        Self {}
    }
}

impl SimpleEvaluator {
    /// Simple evaluation - just uses raw scores like the old AI
    fn simple_eval(player_state: &crate::game::PlayerState) -> i16 {
        let mut s: i16 = 0;
        // Old evaluation: 20 points for final score
        s += player_state.calculate_score() as i16 * 20;
        // 1 point for each raw score point
        s += player_state.score_sum() as i16;
        s
    }
}

impl minimax::Evaluator for SimpleEvaluator {
    type G = TigrisAndEuphrates;

    fn evaluate(&self, state: &<Self::G as minimax::Game>::S) -> minimax::Evaluation {
        let s1 = Self::simple_eval(state.players.get(Player::Player1));
        let s2 = Self::simple_eval(state.players.get(Player::Player2));

        // Standard negamax: positive = good for player to move
        let next = state.next_player();
        if next == Player::Player1 {
            s1 - s2
        } else {
            s2 - s1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use minimax::{Negamax, Random, Strategy, Game};

    /// Helper function to play a single game between two strategies
    /// Returns the winner (Player1, Player2, or None for draw)
    fn play_game<S1: Strategy<TigrisAndEuphrates>, S2: Strategy<TigrisAndEuphrates>>(
        p1_strategy: &mut S1,
        p2_strategy: &mut S2,
        max_moves: usize,
    ) -> Player {
        let mut game = TnEGame::new();
        let mut move_count = 0;

        while TigrisAndEuphrates::get_winner(&game).is_none() && move_count < max_moves {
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
                    if let Some(next) = TigrisAndEuphrates::apply(&mut game, mv) {
                        game = next;
                    }
                    move_count += 1;
                }
                None => break,
            }
        }

        game.winner()
    }

    /// Test that the improved AI beats a random player consistently
    #[test]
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
            let mut random_strategy = Random::<TigrisAndEuphrates>::new();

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
        println!("AI wins: {}, Random wins: {}, Draws: {}", ai_wins, random_wins, draws);
        println!("AI win rate: {:.1}%", (ai_wins as f64 / num_games as f64) * 100.0);
        
        // The AI should win at least 50% of games against random
        assert!(
            ai_wins >= num_games / 2,
            "AI should beat random at least 50% of the time, but only won {} out of {} games",
            ai_wins,
            num_games
        );
    }

    /// Test that the improved AI (depth 2) beats the simple/old AI (depth 1)
    #[test]
    fn test_improved_ai_beats_simple_ai() {
        let num_games = 2;
        let mut improved_wins = 0;
        let mut simple_wins = 0;
        let mut draws = 0;

        for i in 0..num_games {
            // Alternate who goes first
            let improved_is_p1 = i % 2 == 0;
            
            let mut improved_ai = Negamax::new(Evaluator::default(), 2);
            let mut simple_ai = Negamax::new(SimpleEvaluator::default(), 1);

            let winner = if improved_is_p1 {
                play_game(&mut improved_ai, &mut simple_ai, 200)
            } else {
                play_game(&mut simple_ai, &mut improved_ai, 200)
            };

            match winner {
                Player::Player1 if improved_is_p1 => improved_wins += 1,
                Player::Player2 if !improved_is_p1 => improved_wins += 1,
                Player::Player1 if !improved_is_p1 => simple_wins += 1,
                Player::Player2 if improved_is_p1 => simple_wins += 1,
                _ => draws += 1,
            }
        }

        println!("\n=== Improved AI vs Simple AI Results ===");
        println!("Improved AI wins: {}, Simple AI wins: {}, Draws: {}", improved_wins, simple_wins, draws);
        println!("Improved AI win rate: {:.1}%", (improved_wins as f64 / num_games as f64) * 100.0);
        
        // The improved AI should win at least half the games against the simple AI
        assert!(
            improved_wins >= simple_wins,
            "Improved AI should beat simple AI at least as often, but won {} vs {} games",
            improved_wins,
            simple_wins
        );
    }

    /// Test that deeper search produces better results
    #[test]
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
        println!("Deep AI wins: {}, Shallow AI wins: {}, Draws: {}", deep_wins, shallow_wins, draws);
        println!("Deep AI win rate: {:.1}%", (deep_wins as f64 / num_games as f64) * 100.0);
        
        // Deeper search should usually win
        assert!(
            deep_wins >= shallow_wins,
            "Deeper search should beat shallower search at least as often, but won {} vs {} games",
            deep_wins,
            shallow_wins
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
        
        println!("Running tournament matches ({} games per matchup)...", games_per_matchup);
        
        // Round-robin tournament
        for i in 0..5 {
            for j in (i+1)..5 {
                for game_num in 0..games_per_matchup {
                    let i_is_p1 = game_num % 2 == 0;
                    
                    // Create strategies for this matchup
                    let winner = match (i, j) {
                        // Random vs others
                        (0, 1) => {
                            let mut p1 = Random::<TigrisAndEuphrates>::new();
                            let mut p2 = Negamax::new(SimpleEvaluator::default(), 1);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        (0, 2) => {
                            let mut p1 = Random::<TigrisAndEuphrates>::new();
                            let mut p2 = Negamax::new(SimpleEvaluator::default(), 2);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        (0, 3) => {
                            let mut p1 = Random::<TigrisAndEuphrates>::new();
                            let mut p2 = Negamax::new(Evaluator::default(), 1);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        (0, 4) => {
                            let mut p1 = Random::<TigrisAndEuphrates>::new();
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        // Simple AI matchups
                        (1, 2) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 1);
                            let mut p2 = Negamax::new(SimpleEvaluator::default(), 2);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        (1, 3) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 1);
                            let mut p2 = Negamax::new(Evaluator::default(), 1);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        (1, 4) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 1);
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        (2, 3) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 2);
                            let mut p2 = Negamax::new(Evaluator::default(), 1);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        (2, 4) => {
                            let mut p1 = Negamax::new(SimpleEvaluator::default(), 2);
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
                        }
                        // Improved AI matchups
                        (3, 4) => {
                            let mut p1 = Negamax::new(Evaluator::default(), 1);
                            let mut p2 = Negamax::new(Evaluator::default(), 2);
                            if i_is_p1 { play_game(&mut p1, &mut p2, 200) }
                            else { play_game(&mut p2, &mut p1, 200) }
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
                    if i_score == 1.0 { results[i][j] += 1; }
                    if j_score == 1.0 { results[j][i] += 1; }
                    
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
            println!("║  {:>4} │ {:25} │ {:>10.0} │ {:>10} ║", 
                     rank + 1, names[*idx], elo, vs_random);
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
        println!("   🎯 Our AI's expected win rate vs Random: {:.1}%", win_rate);
        println!();
        
        // Context for Board Game Arena
        println!("🌐 Board Game Arena Context:");
        println!("   • BGA uses ELO for T&E rankings");
        println!("   • Top 3 players have ELO > 300 above average");
        println!("   • Our AI shows {:.0} ELO above random baseline", elo_diff);
        println!();
        
        // Note about statistical significance
        println!("⚠️  Note: With only {} games per matchup, results can vary.", games_per_matchup);
        println!("   Increase games_per_matchup for more statistically significant rankings.");
        
        // This is a benchmark test - no assertions, just reporting
        // The ELO results speak for themselves
    }
}
