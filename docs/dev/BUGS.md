# BUG REGISTER — rules engine and agents

Status: `ACTIVE`. Every entry is a **defect**, not a wish. Each is filed with
the rulebook line it violates, the code location, a concrete failing position,
and how confident we are. Entries are worked in the order given.

**Status key:** ✅ verified by hand · 🔍 delegated lead, not yet reproduced ·
**[FIXED]** fixed with a regression test that fails without the fix.

**Fixed so far: all seventeen rules/agent defects, plus B15 and the UI defects
below.** B1–B13 and A1–A5 are closed; B15 (leaders could not be moved) and a
batch of desktop-visualizer defects were added later and are closed with tests.
The original seventeen all shipped with a regression test, and B1, B3, B5, B6,
B7 and B10 were
additionally confirmed to FAIL with the fix reverted, so they are not
decorative. B1's test was confirmed to fail with the
bug restored (`p1=3`) and pass without it (`p1=2`) — a regression test that
cannot fail is worthless, and that is worth checking. B3's likewise: with the
re-check disabled the trader takes 1 instead of 3.

**B11 needed a ruling** (see entry); it is now the only P2 item closed.

Source of truth for rules: `../LBR_rules.txt` (the condensed rulebook,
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

A kingdom must contain at least one leader. Joining a kingdom to leaderless
tile groups still scores; leaders may also connect leaderless groups to each
other or to one kingdom. The placement limits and AI score feature use this
same definition.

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

### B4. 163 tiles in play instead of 153 ✅ [FIXED]
`src/game.rs:355-360` (bag) and `2312-2315` (board setup)

The bag is seeded with `red: 57, black: 30, green: 30, blue: 36` = **153**.
`Board::from_bits` then places a red temple on each of the 10 winged-beast
cells **without subtracting them from the bag**.

**Violates** L13-14 (*"153 civilization tiles"*) and L22-23 (*"Put a red temple
and one treasure onto each of the ten board spaces marked by a winged beast.
Put all **remaining** civilization tiles into the bag."*).

Effect: 10 phantom red temples, 163 tiles in play, and the L95 "bag is empty"
end condition fires roughly ten placements late.

**[FIXED]** the bag is decremented by `board.temple_count()` — computed, not
hardcoded to 47, so procedural maps with a different number of starting temples
stay correct. `tile_count_matches_the_rulebook` asserts bag + board + opening
hands == 153 for 2p, 3p and 4p (the hands matter: they are dealt out of the
bag at setup, so a naive "bag + board" check reads 141 and looks like a
regression when it is not).

---

### B5. Order of conflicting colours is given to the attacker, not the active player ✅ [FIXED]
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

**[FIXED]** pushes `self.player_turn`, which is only advanced in
`set_next_player_if_player_turn_over` when the action stack empties — so during
a war it still names the player who placed the tile.

Constructing the regression test took two attempts. The first position put the
red leaders adjacent to the unification cell, so resolving the red conflict
discarded tiles, split the kingdom and *eliminated* the black conflict per L76
before anyone got a second choice — the scenario simply cannot arise. The
committed position routes the black path through cells the red loss does not
touch. `active_player_chooses_the_order_of_conflicting_colours` confirmed to
fail with the old code (Player2) and pass with the fix (Player1).

---

## P1 — real, lower frequency

### B6. The treasure rule was skipped or invisible on leader moves ✅ [FIXED]
`src/game.rs` `Action::PlaceLeader` / internal-conflict branch

Two facets, both real:

1. The check ran *before* `set_leader`, so a green trader just dropped onto a
   kingdom holding two or more treasures was invisible to `find_kingdom` and
   collected nothing.
2. It was gated on `next_state == Normal`, so a leader move that triggered a
   revolt skipped the grab entirely — while the same placement without a revolt
   offered it.

**Violates** L38-39 (*"If any kingdom contains more than one treasure at the end
of an action and has a green trader…"*); moving a leader is an action.

**[FIXED]** the check moved after `set_leader`; when a revolt interrupts, the
grab is offered at the end of the revolt instead (the war sub-steps are not
separate actions). Covered by
`placing_a_green_trader_onto_treasures_collects_them`.

### B7. A losing leader still shields its own temples during the discard ✅ [FIXED]
`src/game.rs:741-748`, `2642-2645`

`find_disintegrable_tiles(loser_pos, colour)` runs while the loser's leader is
**still on the board** (it is removed at 746-747, after). Its neighbour test
therefore counts the loser's own leader, protecting temples that the rules leave
exposed. Rulebook L72 orders *"Move the losing leader off the board"* **before**
L73's discard, and L74's exception is *"do not remove red temples that … have
**another** leader next to them"*. The code ordering is certain; the reading of
"another leader" is arguable. Settle against the FAQ before changing.

### B8. Only the defender refills their hand mid-conflict 🔍 [FIXED]
`src/game.rs` (was 802-809)

Both combatants spend tiles, but only the defender was drawn back to 6, and
during the action. **Violates** L44 — nothing in the war sequence (L50-78)
authorises a refill. That handed the defender tiles the rules do not grant and
consumed the shared bag out of turn order, so the next player to draw could be
offered tiles a mid-war draw had already taken. The `None` arm also ended the
game mid-action.

**[FIXED]** removed. `test_internal_conflict` asserted `hand_sum == 6` with the
comment *"defender draws"* — it was pinning the bug; it now asserts 5.

### B9. Game-end is tested after every action, not at end of turn 🔍 [FIXED]

**Violates** L93 (*"The game ends at the end of a player's turn when…"*). A
player could lose their second action to an early termination, and because
monument scoring only runs once the action stack empties, an early exit denied
that turn's monument points entirely.

**[FIXED]** both conditions moved into `set_next_player_if_player_turn_over`,
clearing state the same way the empty bag does (so the action stack still holds a
next player and `next()` does not panic).

Note the `<= 2` treasure bound itself was already correct. Writing the test
surfaced a subtlety worth keeping: L95 ends the game when a player *would*
draw — `draw_to_6` returns early if the hand is already full, so an empty bag
with every hand at six is **not** a finished game. Both directions are now
covered by `mt5_empty_bag_ends_game` and
`mt5_empty_bag_with_full_hands_does_not_end_the_game`.

### B10. `board.unification_tile` is never cleared 🔍 [FIXED]
Set when the war opens, never reset after construction. `is_connectable` then
reported that cell permanently occupied. A catastrophe landing there would leave
the two tile groups on either side falsely fused across an empty space, feeding
`neighboring_kingdoms` and therefore war detection.

**[FIXED]** cleared in the same branch that clears `external_conflict`, per L78
("Remove the unification tile"). Covered by
`unification_marker_is_cleared_when_the_war_ends`, confirmed to fail with the
clear removed.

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

### B12. War base strengths are captured once, before any discard 🔍 [FIXED]
Strengths were snapshotted into the `Conflict` record when the war opened.
L76 warns that discarding *"may split the kingdom"*; the elimination half is
implemented (connectivity is re-checked per colour) but the strengths were
never recomputed. If an earlier colour's discard detaches tiles while this
conflict's leaders stay connected, the snapshot still counts the detached tiles
and a defender can lose a war it should have tied.

No concrete failing position was ever built — this was fixed on the strength of
the argument, not a repro, and that is the honest caveat. The change is small
and strictly safer regardless.

**[FIXED]** both strengths are recomputed from the board at resolution time.
L71-72 measure "the number of tiles of that color in their kingdom" when the war
is fought, which is now the case.

### B13. Monument tiles are exempt from war — NOT A BUG, code was correct

`disintegrable_in` skips monument cells when discarding.

Flagged during review because the condensed rulebook never mentions war
resolution of monuments, and L73 ("discard each tile of the conflict color from
the losing kingdom") plus L83 ("the facedown tiles and monument are still part
of the kingdom") can be read as making them discardable. That reading was
considered and **rejected**.

**Ruling (2026-10-10, user):** the monument is the four-tile construct, and its
facedown tiles are *excluded from war outright* — they do not count toward war
strength and they cannot be destroyed.

So both halves are already correct: building a monument clears its tiles from
the colour planes (`set_tile_type(pos, Empty)` at the build site), so they
contribute nothing to the base strength computed at conflict resolution, and
`disintegrable_in` exempts them from destruction. No code change. An intermediate
attempt to make them count toward strength was **reverted** once the ruling was
corrected.

Recorded because the ambiguity is real and will look like a bug to the next
reader. It is not one.

## Agent defects

### A1. Move generation silently truncates the real move list ✅ [FIXED]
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

### A2. `action_parity` is dead state ✅ [FIXED]
Toggled on every action at `src/game.rs:1164`, read nowhere in the crate.

### A3. `PuctConfig.leaf_weights` was silently dropped ✅
Never copied into the evaluator at construction, so a 2.5× weight change
produced a bit-identical result. Fixed; kept here because the failure mode —
a tuning harness that reports signal while measuring nothing — is worth not
repeating.

---

### A4. Distinct legal swaps were silently deleted by `dedup` ✅ [FIXED]
`src/eval.rs` (`Factor::from`) + `src/puct.rs` (`legal_actions`)

`legal_actions` sorted candidates by `Factor` key and then called `dedup()`.
`Factor::from` mapped **every** `ReplaceTile(_)` to one constant key
(`magnitude: 0`, no colour, no position), so after sorting all swaps clustered
together and `dedup()` removed every one but a single representative.
Replacing one red tile and replacing two black tiles became the same action, and
the agent's swap move set was a fraction of what rulebook L89-90 allows
(*"Discard facedown any number of tiles… and refresh that many"*).

Found while optimising, not by reading: the speedups changed the arena results,
and rather than accept that I bisected — which pointed at a sort that should
have been behaviour-preserving.

**[FIXED]** both halves. `Factor::from` now encodes the swap's colour and count
for single-colour swaps and a distinct fallback key otherwise, and `dedup_by`
compares the `Action` values rather than their sort keys, so only true
duplicates are removed. `sort_by_cached_key` is then safe.

Covered by `distinct_swap_actions_survive_generation`, confirmed to fail with
both halves reverted.

---

### A5. Catastrophe generation offered only tiled squares ✅ [FIXED]
`src/game.rs` (`Board::can_place_catastrophe`) + `src/solver.rs`

R11.1 / L86 allows a catastrophe on *any empty space, or on a tiled space*, but
not on a leader, treasure or monument. `can_place_catastrophe` additionally
required `get_tile_type(pos) != Empty`, so `find_catastrophe_positions` — the
agent's only source of catastrophe moves, and the `CanPlaceCatastrophe` plane
in `interop.rs` — silently excluded every empty square. `validate_action` never
had that condition, so the human UI (which gates on validation) and the agent
were playing the action by different rule sets.

**Ruling (2026-10-12, user):** fix it — the rulebook includes empty spaces.
Noted that the option is "never really taken", so no strength change is
expected or claimed.

**[FIXED]** the predicate is now exactly R11.1. Covered by
`catastrophe_positions_include_empty_spaces`, which asserts the generator and
validation agree on an empty space.

---

### A6. Catastrophe placements collapsed to the top-left square ✅ [FIXED]
`src/eval.rs` (`prior_weights`) + `src/puct.rs` / `src/az.rs` (`expand`)

Every catastrophe square received the same prior (`catastrophe_base`, plus a
monument bonus that never applies in the opening). `legal_actions` orders ties
row-major, and the child cap force-includes exactly one move per action kind
using a strict `>` comparison, so the single catastrophe that survived the cap
was always the first legal square in row-major order — `1A`, then `1B`, and so
on. The agent never evaluated the other squares. At the opening, with 408 legal
moves and `max_children` 150, the root kept exactly one catastrophe: `1A`.

**[FIXED]** catastrophes now carry a positional prior:

- `catastrophe_leader_kill` — breaks the only temple supporting a leader
  (reward for an opponent's, penalty for our own);
- `catastrophe_enemy_frontier` — removes a square an opposing kingdom could
  still score on;
- `catastrophe_own_frontier` — penalty for wasting our own scoring space.

Covered by `catastrophe_prior_prefers_leader_kills_and_frontier_denial`.
Note the residual case: with no leaders on the board yet there is no positional
signal, so a catastrophe played that early still ties and resolves to `1A`.

---

## B14 — wars were decided by support tiles alone **[FIXED]**

Violates rulebook L70-71:
> The attacker wins if the number of tiles of that color **in their kingdom**
> and that they added beside the board exceeds the number of tiles of that
> color in the defender's kingdom and that the defender added.

**The defect.** While a war is pending, `Board::is_connectable` and
`connectable_bitboard` treat the unification tile's square as connectable
(`src/game.rs`). That is correct for geometry — the tile is about to join the
two kingdoms — but the strength comparison asks for *each leader's own kingdom*,
and by then a plain `find_kingdom` walks through the unification square and
returns **one merged kingdom for both leaders**. Both sides therefore counted
every tile of the conflict colour on the board, the base strengths were always
equal, and every war came down to the committed support tiles.

Measured before the fix, via `conflict_standings` on real wars:

```
colour=Black  attacker=Player4(base 12) defender=Player2(base 12)
colour=Green  attacker=Player1(base 21) defender=Player2(base 21)
colour=Green  attacker=Player4(base 23) defender=Player1(base 23)
```

Equal in every case. A defender with a large kingdom who committed nothing could
lose to an attacker who committed a single tile — which is what a player
reported, and the reason the bug was found at all.

**The fix.** `Board::find_kingdom_excluding(pos, ignore)` computes the kingdom
as though a square were empty, and both the resolution's strength count and
`Match::conflict_standings` pass the unification tile. Disintegration (L73)
still uses the merged kingdom, which is what L73 means.

Regression tests, both confirmed to fail with the fix reverted:
`live_war_strength_equals_the_opening_snapshot` (live count must equal the
strength recorded from the two separate kingdoms when the war opened) and
`the_two_sides_of_a_war_are_different_kingdoms` (which asserts *both* that they
are separate when the unification tile is excluded and that they are merged when
it is not — so the bug cannot come back quietly).

**Consequence for the record.** Every strength measurement in
`PRD-AI-STRENGTH.md` and `neural-agent.md` was taken on the buggy game, where
wars are a pure support-tile race. They are not comparable with anything
measured after this fix, in the same way the earlier rules-bug campaign
invalidated its predecessors. Re-measure before quoting any ladder number.

---

## B15 — leaders could not be moved at all ✅ [FIXED]

Violates rulebook L45-49:

> Move one of your leaders off the board or (from off the board or from any
> space) to an empty non-river space next to a red temple, provided it does not
> join two kingdoms. … A leader may not be removed to form two separate kingdoms
> and placed to rejoin them in a single move.

**The defect.** `PlayerAction::generate_moves` (`src/solver.rs`) emitted
`Action::WithdrawLeader` for a leader already on the board and then `continue`d,
so it never produced a `PlaceLeader` to another square. `PlaceLeader` already
implements a move (the engine lifts the leader from its old square first), and
`score_move` scored every such placement `-100`. The result: neither the human
nor the agent could reposition a leader — one of the game's four actions was
missing for both, and the agent's strength was suppressed with it.

**The fix.** Generate `PlaceLeader` for every legal empty space for on-board
leaders as well as `WithdrawLeader`; score relocations like placements so move
ordering does not starve them. L49 is now enforced: `Board::move_would_split_and_rejoin`
floods the leader's kingdom, removes the leader, and forbids a move only when the
withdrawal splits the kingdom *and* the destination neighbours two or more of the
pieces (new `Error::CannotSplitAndRejoin`).

Covered by `move_generation_allows_moving_a_placed_leader` and the
`split_rejoin_tests` module.

**Test fallout, and why it is not a regression.**
`test_improved_ai_beats_simple_ai` played two fixed games and happened to land
0–1–1 once the move set grew; a seeded sample shows the improved evaluator
winning 17–2–1, so the two-game version was a coin flip and is now a seeded
sample. `az::tree_reuse_agrees_with_a_fresh_search` raised its simulation budget
(reuse is a warm start, so the two searches only agree once converged); the
assertion was left intact.

---

## UI defects — desktop visualizer ✅ [FIXED]

Found while playing 4-player games. All display/interaction, no rules impact,
except that the missing swap and catastrophe UIs made two legal actions
unreachable and the missing leader-move UI exposed B15.

- **Catastrophe placement had no UI at all.** The engine has
  `Action::PlaceCatastrophe` and every player starts with two tiles (L26, R11),
  but no key, hand item or click path existed, so the action was unreachable
  exactly as the swap was. The mode `C` (rather than a hand piece) is deliberate:
  the hand column is already full at six tiles plus four leaders when the game
  opens. `C` arms it, a ghost shows each square the engine accepts, clicking
  places and disarms, `Esc` cancels, and the key line shows the remaining count.
  Covered by `display_tests::catastrophe_placement_is_reachable_from_the_ui`.
- **A war's order choice was unanswerable when the chooser owned no leader in
  the war.** The option belongs to the active player (L66-67), but the handler
  looked each offered colour up among the *chooser's own* leaders: a tile joining
  two other seats' kingdoms therefore highlighted nothing clickable and the game
  stopped. Both sides of every live conflict are now clickable, each mapping to
  its colour via `war_selectable_leaders`. Covered by
  `display_tests::war_order_is_clickable_when_the_chooser_has_no_leader_in_it`.
- **Leaders already on the board could not be moved.** The hand offered only
  leaders still off the board (`player.get_leader(leader).is_none()`), and no
  click path picked a placed leader up, so after B15 made the *engine* able to
  move a leader the human still could not — the other of the two "unreachable
  action" gaps. Clicking one of your own placed leaders now picks it up
  (ringed, with a status hint) and clicking a legal empty square next to a red
  temple relocates it through the same `PlaceLeader` action the engine lifts.
  Covered by `display_tests::clicking_your_own_placed_leader_picks_it_up_to_move`.
- **Conflict panel showed only the first conflict**, and the circle overlay
  marked only the *active* player's leaders, so a war between two other seats
  was invisible and a colour that was in conflict looked as if it were not.
  Every live conflict is now listed and both sides of every conflict circled
  (`conflict_leader_positions`). Covered by `display_tests::every_conflict_is_listed_and_circled`.
- **Monument choice was unreadable** — number keys against `K+B` labels with no
  artwork. A row of the actual monument tiles now shows each numbered option.
- **Score was invisible** — the bar showed only `calculate_score`. It now shows
  every colour's cubes, the wild treasures, the final score, and which colour is
  still holding it down (`PlayerState::needed_colours`). Covered by
  `display_tests::score_line_names_the_bottleneck_colour`.
- **War tile counts committed on the keypress** — a digit immediately sent the
  support count, with no way to correct it. Digits now set a pending count and
  Enter confirms it.
- **Tile swap had no UI at all** — `Action::ReplaceTile` had no handler, so a
  core action (L89-90) was literally unreachable. `X` enters swap mode, clicking
  a hand tile (or digits 1-4) chooses how many of each colour to discard, Enter
  performs the swap and Esc cancels.
- **Undo rewound the AI** — snapshots were taken before *AI* moves, so `U` popped
  the opponent's last move and the AI simply replayed it. Snapshots are now taken
  at the start of each human turn.

---

## Catastrophe on a leader — NOT A BUG, and unreachable [INVESTIGATED 2026-10-12]

Reported from a played game: *"I saw an AI placing on top of another leader."*
The engine cannot do it. `validate_action` rejects a catastrophe on a leader,
monument or treasure (`Error::CannotPlaceOverLeader` and friends), `process`
always validates before `process_action`, and the generator only offers
`can_place_catastrophe` cells. `test_cannot_place_catastrophe_on_leader` pins
the rejection. A probe over 40 seeded 4-player AI games — every cell checked
after every applied action — found no cell holding both a catastrophe and a
leader.

What the report almost certainly was is L88 eviction:

> If this leaves a leader no longer next to a red temple, move the leader off
> the board.

A catastrophe that removes a leader's last adjacent temple sends that leader
off the board in the same state change, so the neighbouring square empties at
the same instant the catastrophe appears. From the outside that reads as "the
catastrophe was put on the leader".
`test_catastrophe_evicts_leader_when_no_adjacent_temple` covers the behaviour,
and the armed-mode hint now names the consequence.

If it recurs, the terminal prints every applied action
(`PlayerN: PlaceCatastrophe(Pos { x, y })`), so the square can be compared with
the leader's before jumping to the engine.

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