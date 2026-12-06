# 002 — Multiplayer Adaptation (2 / 3 / 4 players)

Status: `SPEC` (implementation tasks M1–M9).

## 1. Player model

- M1.1 `Player` becomes a 4-variant enum: `None, P1, P2, P3, P4` (rename
  `Player1..4`). Existing 2-player code keeps `P1`/`P2` semantics.
- M1.2 `TnEGame` gains `num_players: u8` and `start_player: Player`.
- M1.3 `Players` is `[PlayerState; 4]`; `get`/`get_mut` take `Player` and index
  by `0..num_players`, panicking on inactive seats.
- M1.4 The board tracks owner per space via a 4-entry bitboard array
  (`players: [Bitboard; 4]`), replacing `player1`/`player2`. Keep accessors
  `get_player(pos) -> Player`, `set_player(pos, Player)`.
- M1.5 `Player::next(count)` returns the next **active** seat clockwise
  (ascending index, wrapping to 0).

## 2. Setup by player count

- M2.1 2 players: standard setup; each draws 6.
- M2.2 3 players: standard setup; each draws 6. (No special board variant.)
- M2.3 4 players: standard setup; each draws 6.
- M2.4 The starting player is random (seedable) unless overridden.
- M2.5 Colour/dynasty piece counts are shared and finite across players:
  - leaders ≤ players × 1 per colour,
  - catastrophes and treasures are per-player unlimited on the model layer
    (bag is the only shared finite resource).

## 3. Turn rotation

- M3.1 `play_action_stack` seeds two `Normal` actions for the start player.
- M3.2 When the stack empties, run monument scoring, then push two `Normal`
  actions for `current.next(num_players)` and set `player_turn`.
- M3.3 After the turn, every active player refreshes to 6 (M3.4).
- M3.4 Refresh iterates `0..num_players`; a failed draw (empty bag) marks the
  game end (R13.1).

## 4. Conflicts with 3–4 players

- M4.1 A tile joining kingdoms may create same-colour conflicts among **any**
  two kingdoms. With ≥3 kingdoms we still only ever join **two** kingdoms at a
  time (R8.1 forbids joining three), so each conflict is pairwise — but the same
  colour may appear in both, and different colours may each have a conflict.
- M4.2 Attacker selection (R9.2) generalised: among the conflict's two involved
  players, the attacker is the active player if involved; otherwise the one who
  is next in clockwise order **from the active player**.
- M4.3 All 4 colour-leaders are considered; black conflicts (king vs king) are
  supported.
- M4.4 After a resolution removes tiles, recompute connectedness and drop stale
  conflicts (R9.7) for all players.
- M4.5 Support election is per conflict and per side; a side may pass (0 tiles).
- M4.6 In a 3–4 player game a player not involved in a conflict MUST NOT be
  asked to send support.

## 5. Winner / standings (3–4 players)

- M5.1 Compute `standings: Vec<(Player, u8)>` sorted by final score desc, then
  by tiebreak.
- M5.2 Tiebreak order (deterministic): score → treasures collected → total raw
  cube value → seat index (lower wins). Document in `winner()` docstring.
- M5.3 `winner()` returns a single `Player` for 2p (unchanged) and the top seat
  for Np; `standings()` is the multiplayer-aware API used by search/eval.

## 6. Per-seat fairness for AI evaluation

- M6.1 Self-play MUST rotate agents through seats so each agent plays each
  seat equally often (see [004](004-map-evaluation.md)).
- M6.2 The engine MUST expose `start_player` and `num_players` in serialised
  game logs so seat-bias can be measured.

## 7. Determinism

- M7.1 All randomness (bag draw, starting player, tiebreaks) flows through a
  single seeded RNG. `rand::random` call sites migrate to that RNG.
- M7.2 Given `(map, num_players, seed)`, a game replay is bit-identical.
- M7.3 The agent (PUCT) uses a separate seeded RNG so search does not perturb
  the game RNG stream.

## 8. Backwards compatibility

- M8.1 Existing tests constructing `TnEGame::new()` MUST keep working; default
  `num_players = 2`, `start_player = P1`.
- M8.2 Serialised JSON from the 2-player era MAY be read (serde defaults for new
  fields).

## 9. Acceptance tests

- MT1: A 3-player game completes with all three seats scoring; no panics.
- MT2: A 4-player game completes; `standings()` length == 4.
- MT3: Turn order visits seats in clockwise order repeatedly.
- MT4: A same-colour conflict between the active player and a non-active
  player picks the active player as attacker; between two non-active players
  picks the clockwise-next one.
- MT5: Bag-empty refresh in 4p ends the game exactly once.
