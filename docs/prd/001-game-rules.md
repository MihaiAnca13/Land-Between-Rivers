# 001 — Complete Game Rules

Status: `SPEC` (implementation tracked in `docs/dev/PLAN.md`, tasks R1–R12).

Source of truth: `Tigris_&_Euphrates.txt`. Where the FAQ clarifies the rulebook the
FAQ wins. This document is written as testable requirements.

## 1. Components

- R1.1 The board is `BOARD` (16 wide × 11 tall). Cells are one of: land, river
  (`x`), or a starting treasure+temple (`t`).
- R1.2 There are **153** civilization tiles: red 57, blue 36, green 30, black 30.
- R1.3 Each player starts with: 4 leaders (red/blue/green/black), 2 catastrophe
  tiles, 1 unification tile (model-only), 1 screen, and 6 civilization tiles
  drawn from the bag.
- R1.4 Six monuments exist, one per unordered pair of distinct colours among
  {red, blue, green, black}:
  RedGreen, RedBlue, GreenBlue, BlackRed, BlackGreen, BlackBlue.

## 2. Victory points

- R2.1 Points are red/blue/green/black cubes; small = 1, large = 5.
- R2.2 Treasures are wild cubes that fill the player's currently-lowest colour,
  one cube per treasure, applied greedily.
- R2.3 A player's score is the value of their **fewest-points colour** after
  all treasures are assigned (rulebook Goal, §Victory Points).
- R2.4 `calculate_score` MUST minimise colour score after optimally assigning
  each treasure to the then-lowest colour. (Current impl matches; keep.)

## 3. Turn structure

- R3.1 A turn is **up to two actions**, chosen from:
  Move a leader · Place a civilization tile · Place a catastrophe tile ·
  Swap up to six tiles.
- R3.2 After each individual action the active player checks the **treasure
  rule** (§4) and, after the two actions, monument scoring (§5).
- R3.3 At the end of **any** player's turn, every player refreshes their hand
  to 6 tiles by drawing from the bag.
- R3.4 The active player MAY take the same action type twice, or pass an action.

## 4. Treasure collection

- R4.1 If, at the **end of an action**, a kingdom contains **more than one
  treasure** and has a **green (trader) leader**, that leader's possessor takes
  **all but one** treasure in the kingdom.
- R4.2 When taking treasures the player MUST take treasures on the corner
  (special-border) temples first; after that choice is free.
  Corner spaces: `SPECIAL_BORDER_POSITIONS`.
- R4.3 Each taken treasure increments the taker's treasure count (R2.2).

## 5. Monument scoring

- R5.1 After the active player's actions, for each monument and each colour on
  it, if the monument's kingdom contains a leader of that colour belonging to
  the active player, they gain 1 point of that colour.
- R5.2 Black leaders collect only when black is one of the monument's colours.
- R5.3 A monument's facedown tiles are part of the kingdom but do not support
  leaders (no temple adjacency) and cannot be used for war strength.

## 6. Move a leader

- R6.1 Move one of your leaders from the board, or from off-board, to an
  **empty non-river** space **adjacent to a red temple**, provided the move does
  not join two kingdoms.
- R6.2 A leader MAY join its tile to a kingdom.
- R6.3 You may not remove a leader to split a kingdom and rejoin in one move.
- R6.4 If the destination kingdom already holds a leader of the same colour,
  resolve a **revolt** (§7).

## 7. Revolt (internal conflict)

- R7.1 Attacker = the player placing the new leader; defender = occupant.
- R7.2 The attacking player MAY move any red temples from behind their screen
  to beside the board; then the defender MAY do the same.
- R7.3 Base strength = number of red tiles adjacent to the leader's position.
- R7.4 Attacker wins iff `attacker_base + attacker_added > defender_base +
  defender_added`. Ties go to the **defender**.
- R7.5 Winner gains **1 red point**; losing leader is removed.
- R7.6 All temples beside the board are discarded afterwards.
- R7.7 `is_internal` conflict: support tiles are always red.

## 8. Place a civilization tile

- R8.1 Place a tile from behind your screen on an **empty** space that does not
  join **three or more** kingdoms.
- R8.2 Blue (farm) tiles MUST be placed on river spaces; all other colours MUST
  be placed on non-river spaces.
- R8.3 If the tile does not join two kingdoms: distribute 1 point of the tile's
  colour — to the matching-colour leader's owner in the kingdom; else to the
  black leader's owner; else no point (rulebook §Place a civilization tile).
- R8.4 If the tile joins two kingdoms: place a unification tile, then resolve
  **conflicts between leaders of the same colour** (§9). No point for the tile
  itself.
- R8.5 `can_place_tile` / `nearby_kingdom_count` MUST gate legality (R8.1,
  R8.2).

## 9. War (external conflict)

- R9.1 When a tile joins two kingdoms, for each colour in which **both**
  kingdoms hold a leader of that colour, a conflict is created.
- R9.2 The **attacker** is the active player if involved, otherwise the next
  involved player in clockwise order. The other involved player is defender.
- R9.3 Resolve colours one at a time; the active player chooses the order.
- R9.4 For a colour C: attacker MAY add any C tiles from behind their screen,
  then defender MAY. Attacker wins iff `C_tiles_in_attacker_kingdom +
  attacker_added > C_tiles_in_defender_kingdom + defender_added`. Ties go to
  the **defender**.
- R9.5 Winner gains 1 point of C; loser's leader is removed.
- R9.6 Each C tile in the **losing** kingdom is discarded and awards the winner
  1 point of C each, **except**:
  - red temples supporting a treasure are protected,
  - red temples adjacent to another leader are protected.
  Protected temples are neither removed nor scored.
- R9.7 Discards may split kingdoms and eliminate conflicts in other colours;
  after each resolution, drop any conflict whose leaders are no longer
  connected (`path_find`).
- R9.8 All tiles beside the board are discarded; the unification tile is
  removed; no tile-placement point is awarded.
- R9.9 If the unification tile's own colour has a leader in the merged kingdom,
  that owner scores 1 point of that colour (rulebook unification credit).

## 10. Monument construction

- R10.1 When a newly placed tile completes a **2×2 square of like-coloured
  tiles**, the active player MAY build a matching monument.
- R10.2 Only one monument per colour pair; it MUST be available.
- R10.3 The 4 tiles are turned facedown (treasures stay); the monument marker is
  placed. If not built now it can never be built there.
- R10.4 Any leader no longer adjacent to a temple (because tiles went facedown)
  is removed.
- R10.5 The player MAY decline (`DeclineMonument`).

## 11. Catastrophe

- R11.1 Place a catastrophe on any empty space, or on a tiled space, but **not**
  on a treasure or monument, and not on a leader.
- R11.2 The space becomes permanently empty (no tile, no leader, no treasure).
- R11.3 Any leader no longer adjacent to a temple is removed.
- R11.4 A player has 2 catastrophes per game.

## 12. Swap tiles

- R12.1 Discard any number of tiles (≤ hand size) facedown and draw the same
  number from the bag.
- R12.2 Model: `Action::ReplaceTile(Tiles)`.

## 13. Game end

- R13.1 The game ends at the end of a player's turn when **either**:
  - only **one or two** treasures remain on the board, **or**
  - a player would draw a tile but the bag is empty.
- R13.2 Non-terminating fallback: if no legal action exists, the game ends
  (guarded by `Error::GameOver` + state empty).
- R13.3 Winner = highest final (minimum-colour) score. Ties → draw for 2p;
  joint-winner handling for 3–4p is defined in [002](002-multiplayer.md).

## 14. Rule gaps to close (current engine)

| ID | Gap | Requirement |
|----|-----|-------------|
| G1 | `Player` enum is 2-player only | Generalise to N (§002) |
| G2 | Board stores only `player1`/`player2` bitboards | Generalise |
| G3 | Turn rotation hardcodes Player1↔Player2 | N-player clockwise rotation |
| G4 | Hand refresh draws only P1 and P2 | Refresh all players |
| G5 | External conflicts assume exactly two players | Support >2 kingdoms/leaders |
| G6 | Winner is a single `Player` | Return ranked standings |
| G7 | No 2-player-specific deck/board variant handling | Config by player count |
| G8 | Monster scoring / `get_eval` is 2p-oriented | Multiplayer evaluator ([003]) |
