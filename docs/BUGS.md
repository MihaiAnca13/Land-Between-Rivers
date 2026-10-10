# BUG REGISTER — rules engine and agents

Status: `ACTIVE`. Every entry is a **defect**, not a wish. Each is filed with
the rulebook line it violates, the code location, a concrete failing position,
and how confident we are. Entries are worked in the order given.

**Status key:** ✅ verified by hand · 🔍 delegated lead, not yet reproduced ·
**[FIXED]** fixed with a regression test that fails without the fix.

**Fixed so far:** B1, B2, B3, B11. B1's test was confirmed to fail with the
bug restored (`p1=3`) and pass without it (`p1=2`) — a regression test that
cannot fail is worthless, and that is worth checking. B3's likewise: with the
re-check disabled the trader takes 1 instead of 3.

**B11 needed a ruling** (see entry); it is now the only P2 item closed.

Source of truth for rules: `../Tigris_&_Euphrates.txt` (the condensed rulebook,
101 lines). Where this register and the code disagree, the rulebook wins.

**Verification status.** Items marked ✅ were re-checked by hand against the
cited code during triage, with the failing path traced. Items marked 🔍 came
from a delegated read and have *not* been independently reproduced — treat them
as leads, not verdicts. A test that pins the wrong behaviour is called out
explicitly, because fixing the code will then break the test and that is
expected, not a regression.

---

## P0 — silently changes final scores or game length

### B1. The unification tile awards a victory point ✅ [FIXED]
`src/game.rs:783-799`

When a tile joins two kingdoms, the code places the real tile and then calls
`add_score` for it:

```rust
// credit unification cell
self.board.set_tile_type(*uni_pos, *unification_tile_type);
let kingdom = self.board.find_kingdom(*uni_pos, &mut visited);
if let Some((p, _, _)) = kingdom.get_leader_info(...) {
    self.players.get_mut(p).add_score(...);   // rulebook forbids this
}
```

**Violates** L78: *"Remove the unification tile. (Do not distribute a victory
point as for normal placement of a tile.)"*

Two distinct defects in one block:
1. A point is awarded at all.
2. The block runs **once per resolved conflict colour**, not once per tile. A
   tile producing both a red and a black war awards the same tile **twice**.

Failing position: kingdom A holds P1's red priest and black king; kingdom B
holds P2's red priest and black king; cell U is adjacent to one tile of each.
P1 plays a red tile at U → red conflict resolves → +1 red VP for U → black
conflict resolves → **+1 more red VP for the same tile U**. Correct: zero.

**Fix:** delete the scoring block; keep the `set_tile_type` revert so the real
tile lands. Hoist it out of the per-conflict loop as well.

---

### B2. A tile joining two kingdoms with no same-colour conflict still scores ✅ [FIXED]
`src/game.rs:952-985`

The unification path is only entered when two kingdoms share a leader *colour*
(`leaders.len() > 1`, line 876). Otherwise control falls to the `else` at 952,
which does the ordinary one-victory-point distribution at 980-985.

**Violates** L61 (*"If the tile does not join two kingdoms, distribute one
victory point"*) and L78. Joining two kingdoms suppresses the point regardless
of whether a conflict follows.

Failing position: kingdom A holds P1's red priest, kingdom B holds P2's blue
farmer, U adjacent to both. P1 places a red tile at U → code gives P1 one red
VP. Rulebook: unification tile, no VP.

⚠️ `test place_tile_does_not_trigger_external_conflict` asserts
`score_red == 1`. **The test pins the bug.** Fixing the code requires flipping
that assertion to `0`.

---

### B3. The green trader takes one treasure, not "all but one" ✅ [FIXED]
`src/game.rs:1195-1206`, `654-659`, and `Kingdom.treasures: [Option<Pos>; 2]`
(line 252)

Rulebook L38-40: the possessor of a green trader in a kingdom with more than one
treasure *"takes **all but one** of the treasures in the kingdom"*.

`check_treasure_at` detects the condition correctly but queues exactly **one**
`TakeTreasure` extra action, and `Action::TakeTreasure` takes exactly one
(`score_treasure += 1`). Worse, `Kingdom.treasures` is a fixed 2-element array,
so `find_kingdom` cannot even *record* a third treasure.

| treasures in kingdom | rulebook | code |
|---|---|---|
| 2 | take 1 | take 1 ✅ |
| 3 | take 2 | take 1 ❌ |
| 4 | take 3 | take 1 ❌ |

Failing position: a late-game kingdom containing three winged-beast treasures
and P1's green trader. Any action touching it queues a single take; two
treasures remain sitting in P1's own kingdom under their own green trader,
which can never trigger a second grab.

**Fix:** widen `Kingdom.treasures` to a `Vec`/`Bitboard` and queue `n-1` takes,
or take them atomically in one action. The `[Pos; 2]` type is structural and
must change.

---

### B4. 163 tiles in play instead of 153 ✅
`src/game.rs:355-360` (bag) and `2312-2315` (board setup)

The bag is seeded with `red: 57, black: 30, green: 30, blue: 36` = **153**.
`Board::from_bits` then places a red temple on each of the 10 winged-beast
cells **without subtracting them from the bag**.

**Violates** L13-14 (*"153 civilization tiles"*) and L22-23 (*"Put a red temple
and one treasure onto each of the ten board spaces marked by a winged beast.
Put all **remaining** civilization tiles into the bag."*).

Effect: 10 phantom red temples, 163 tiles in play, and the L95 "bag is empty"
end condition fires roughly ten placements late.

**Fix:** seed the bag at `red: 47` (or subtract the placed temples during setup).

---

### B5. Order of conflicting colours is given to the attacker, not the active player ✅
`src/game.rs:825-833`

```rust
self.play_action_stack.push((
    attacker,                 // attacker of the conflict just resolved
    PlayerAction::SelectLeader { .. },
));
```

**Violates** L66: *"If there are multiple colors for which both kingdoms have a
leader, **the active player** chooses the order."* The first choice is correctly
offered to the active player; every subsequent choice goes to `attacker`, a
local bound at `game.rs:691`.

**Why no test catches it:** in 2p the two same-colour leaders must belong to the
two seats, so `attacker == current_player` always. The bug is invisible until
there are three or more players — i.e. it only manifests in the game humans
actually play.

Failing position: P2 owns kingdom A (red priest + black king), P3 owns kingdom B
(red priest + black king), U adjacent to both, and it is P1's turn with P1 owning
no leader in either. P1 picks the first colour; P2 then picks the second.

**Fix:** push `current_player` (the active player), not `attacker`.

---

## P1 — real, lower frequency

### B6. A leader move that causes a revolt never offers the treasure grab 🔍
`src/game.rs:999-1001` and the internal-conflict branch ending ~`711-728`

The normal-action path calls `check_treasure_at`; the internal (revolt) branch
ends at `evict_leader` without it. **Violates** L38-39 (*"If any kingdom
contains more than one treasure at the end of an action…"*). Same placement
without a revolt does offer the grab. Unreproduced — confirm before fixing.

### B7. A losing leader still shields its own temples during the discard ✅/🔍
`src/game.rs:741-748`, `2642-2645`

`find_disintegrable_tiles(loser_pos, colour)` runs while the loser's leader is
**still on the board** (it is removed at 746-747, after). Its neighbour test
therefore counts the loser's own leader, protecting temples that the rules leave
exposed. Rulebook L72 orders *"Move the losing leader off the board"* **before**
L73's discard, and L74's exception is *"do not remove red temples that … have
**another** leader next to them"*. The code ordering is certain; the reading of
"another leader" is arguable. Settle against the FAQ before changing.

### B8. Only the defender refills their hand mid-conflict 🔍
`src/game.rs:802-809`

Both combatants spend tiles, but only the defender is drawn back to 6, and
during the action. **Violates** L44 (*"At the end of any player's turn, each
player refreshes their hand"*) — nothing authorises a mid-action refill. Consumes
bag out of turn order, and an exhausting draw here ends the game early.

### B9. Game-end is tested after every action, not at end of turn 🔍
`src/game.rs:1038`

```rust
if self.board.available_treasures_count() <= 2 || self.bag.is_empty() { (None, extra_actions) }
```

**Violates** L93 (*"The game ends at the end of a player's turn when…"*). Two
consequences: a player can lose their second action to an early termination,
and because monument scoring only runs when `play_action_stack` empties
(`1115`), an early exit denies that turn's monument points entirely. Note the
`<= 2` bound itself is correct (fixed earlier this session); the **timing** is
the defect.

### B10. `board.unification_tile` is never cleared 🔍
Set at `src/game.rs:925`, never reset after init at `2292`. `is_connectable`
(`2343`) then reports that cell permanently occupied. If a catastrophe later
lands there — `validate_action:501-515` does not exclude it — the space keeps
fusing the tile groups on either side, corrupting `neighboring_kingdoms`
(`2374`), which is the sole driver of war detection.

---

## P2 — needs a ruling before touching

### B11. Border-treasure priority was a hardcoded two-cell list ✅ [FIXED] 🔍
`src/game.rs:23-31` (removed)

`SPECIAL_BORDER_POSITIONS` contained `(1,15)` and `(8,14)` only. Rulebook L40:
*"They must take the treasures on the corner temples first but may freely choose
after that."* But the ten winged-beast cells are `(0,10) (1,1) (1,15) (2,5)
(4,13) (6,9) (7,1) (8,14) (9,6) (10,10)`, and only some are corners, so the
condensed text did not settle the intent.

**Ruling (2026-10-10, user):** *"for the corner temples, it just means that the
ones closer to an edge should be taken first. if equal, the player chooses."*

Implemented as `game::edge_distance(pos) = min(x, H-1-x, y, W-1-y)`, compared
against the minimum over the available treasures; strictly greater is rejected
with `MustTakeBorderTreasureFirst`, equal is free. That makes priority a total
order rather than a fixed set, so `(1,15)` and `(0,10)` — both distance 0 — are
correctly tied, where the old list made them differ.

`SPECIAL_BORDER_POSITIONS` deleted: after the change it was referenced only by
`test_special_border_positions_defined`, which asserted the now-superseded
interpretation. Leaving it would invite the next reader to use it.

Covered by `test_must_take_border_treasure_first` (tie is a free choice),
`test_treasure_farther_from_edge_must_wait` (priority is enforced), and
`test_edge_distance_is_min_distance_to_any_edge`.

### B12. War base strengths are captured once, before any discard 🔍
`src/game.rs:901-914` snapshots `attacker_base_strength` / `defender_base_strength`
from the pre-merger kingdoms. L76 warns that discarding *"may split the kingdom
and eliminate conflicts in other colors"* — the elimination half is implemented
(`813-814` re-checks connectivity) but the strengths are never recomputed. Could
make a defender lose a war it should have tied. No concrete failing position
found yet.

### B13. Monument tiles are exempt from war disintegration 🔍
`src/game.rs:2651-2654` skips monument cells when discarding. L83 addresses
monument tiles only in the context of leader support, not war removal. The
condensed rulebook is silent. Flagged so the choice is deliberate; do not change
without the official text.

---

## Agent defects

### A1. Move generation silently truncates the real move list ✅
`src/solver.rs:421-449`

```rust
let max_leader_positions = 5.min(leader_spaces.len());
...
for pos in leader_spaces.iter().take(max_leader_positions) { ... }
```

and `for pos in catastrophe_positions.iter().take(5)`.

Both caps select an arbitrary prefix in row-major board order, so early game the
agent only ever considers leader placements in the top-left region — a systematic
positional bias, not merely a narrowing. `ReplaceTile` is likewise restricted to
one-of-a-colour or all-of-a-colour where the rules allow any count.

This is **shipped behaviour**: PUCT uses this same generator, so the 4p agent the
user plays against cannot see most leader placements. Ruled by `max_children`
downstream instead.

### A2. `action_parity` is dead state ✅
Toggled on every action at `src/game.rs:1164`, read nowhere in the crate.

### A3. `PuctConfig.leaf_weights` was silently dropped ✅
Never copied into the evaluator at construction, so a 2.5× weight change
produced a bit-identical result. Fixed; kept here because the failure mode —
a tuning harness that reports signal while measuring nothing — is worth not
repeating.

---

## Deliberately not changing (recorded so it is a decision)

- **`expected_final_score` / `modern_value`** (`src/eval.rs`): the bag-aware
  evaluator. Measured *best* of all candidates on outcome correlation (86.2% sign
  agreement) and played *worst* (9.0% vs the incumbent's 48.4%). Its flaw is
  known and diagnosed — capping each colour's claim by *current* frontier
  collapses the minimum back to banked VP. Kept, off by default, as a documented
  failure.
- **`eval::TUNED`**: fitted weights that scored 3.26 vs the incumbent's 3.88 on
  a held-out seed. Kept so the failure reproduces; not the default.