# Implementation Plan

Tracks the PRD in `docs/prd/`. **Priority (2026-11 revision): the agent is now
good enough that procedural-map generation and balance evaluation are active
again. See [Phase X](#phase-x--procedural-maps--balance-evaluation-2026-11--active);
it supersedes the deferred plan in `docs/prd/004-map-evaluation.md`.**

Ordering: `000` overview · `001` rules · `002` multiplayer · `003` baseline
heuristic PUCT · `PRD-AI-STRENGTH.md` (active) · `004` maps (deferred).

## Phase R — Rules engine  (PRD 001)  ✅ done

- [x] R1–R11 complete; N-player generalisation; seeded determinism; `perft` stable.

## Phase M — Multiplayer  (PRD 002)  ✅ done

- [x] M1–M9; tests MT2–MT5; engine verified seat-fair via random-agent control.

## Phase B0 — Baseline heuristic PUCT  (PRD 003)  ✅ done (weak)

- [x] PUCT, factorized actions, heuristic priors + ε, domain evaluator,
      multiplayer backup, budget/report.
- [x] Fixes: graded value signal, full-state Zobrist, per-kind top-K diversity,
      hard depth cap (OOM fix), repetition handling.
- [ ] **Known gap: loses to `Negamax` depth 1** → this is why Phase A below exists.

## Phase A — AI strength  (PRD-AI-STRENGTH)  ⬅ ACTIVE

Ladder yardstick is now **4p** (`arena4`). The old Negamax d1/d2/d4 rungs are
unreachable as targets — alpha-beta does not play this game (see
`PRD-AI-STRENGTH.md` §2). They remain as a 2p sanity check only.

### Bug campaign 2026-10-10 — the register is closed, the game changed

[`BUGS.md`](BUGS.md) is fully worked: **B1–B13 and A1–A4 all closed**, 94 tests
passing. Thirteen of those were defects that silently changed final scores or
game length, so **every number recorded before this campaign was measured
against a different game** and the ladders below are stale by construction.

The ones that moved scores:

- The unification tile awarded a victory point the rulebook forbids, once per
  conflict colour rather than once per tile.
- A tile joining two kingdoms scored even with no same-colour conflict. A
  passing test asserted the buggy value.
- The green trader took one treasure where the rule says "all but one", and
  `Kingdom.treasures` could not represent a third treasure at all.
- 163 tiles were in play instead of 153, so the bag-empty end condition fired
  about ten placements late.
- The active player did not choose the order of conflicting colours — the
  attacker did. Invisible in 2p, wrong in 3–4p.
- In a priest war the losing leader shielded its own temples from
  disintegration, costing the winner their points.
- Only the defender was refilled mid-war, and the game could end mid-action.

Also fixed: the rules' "corner temples" first (L40) was a hardcoded two-cell
list and is now proximity to a board edge with ties free; move generation no
longer truncates leader or catastrophe placement to the first five squares in
row-major order (a positional bias that shipped in the playable agent); and
game-end now fires at the end of a turn rather than after every action.

Every fix has a regression test. B1, B3, B5, B6, B7 and B10 were additionally
confirmed to **fail with the fix reverted** — a regression test that cannot fail
is decoration, and this suite already had a 5% flake rate before that was fixed.

### Performance profile (2026-10-10)

`perf` needs `kernel.perf_event_paranoid <= 1`; it is 4 here and not writable,
and valgrind is not installed, so the search is instrumented directly
(`puct::bench::profile_search`). Guessing at this twice produced two wrong
answers, so every number below was measured.

Per simulation, at 1500 sims: **~49–55 µs**, of which **2.7 expansions × 14.4 µs
`expand()` = ~80%**. Everything else is minor: `select_child` 0.34 µs per call,
`state_hash` 0.09 µs, `TnEGame::clone` 0.09 µs, leaf eval 0.03 µs, `process`
0.11 µs.

Fixed, cumulatively 79 s → ~14 s on a fixed 16-game 4p benchmark (~5.6×):

| change | why it cost |
|---|---|
| hoist `nearby_kingdom_count` out of per-move validation | ~200 identical board-wide flood fills per expansion |
| precompute leader kingdoms in `prior_weights` | ~1800 flood fills per expansion |
| `sort_by_cached_key` in `legal_actions` | key rebuilt on every comparison |
| keys precomputed before the top-K sort in `expand` | ~2000 comparisons × 2 `Factor` builds |
| membership mask instead of `chosen.contains` | quadratic in child count |
| `[usize; 11]` instead of a `HashMap` per expansion | allocation + hashing for 11 kinds |

Two attempted optimisations were **reverted** because measurement showed no
gain: an inline mirror of each child's repetition flag (81.7 → 80.6 µs/sim, i.e.
noise), and a rewrite of `prior_weights` that briefly changed behaviour. The
cache-miss theory behind the first was simply wrong — `select_child` is 0.34 µs
and was never the problem.

Remaining known headroom: 2.7 expansions per simulation is high for MCTS
(standard is ~1, since a simulation should reuse the tree rather than expand a
fresh path down to `max_depth`). That is a design question, not a constant
factor, and is the next thing to look at.

### Review 2026-10-10 — what the numbers below actually mean

The samples recorded here (16–28 games, e.g. "57% vs Negamax d1") are **not
readable**. A 28-game win rate carries a 95% interval of roughly ±17 points,
which cannot separate the recorded result from a coin flip. `head-to-head` now
prints a Wilson interval and a significance flag on every match; claims must be
argued from the interval's lower bound.

Findings that changed the plan:

1. **The target is 3–4 players.** The rulebook opens with "A game for 3 to 4
   players"; 2p is an off-spec convenience. Alpha-beta is *wrong* for 3–4p, not
   merely weak — it negates on every seat change, assuming the opponent is
   minimising you, whereas every seat maximises its own score. `EngineEvaluator`
   was also a hardcoded `P1 − P2`. So the 4p agent is PUCT and the alpha-beta
   engine stays a 2p measuring stick.
2. **There was no 4p measurement at all** — `head_to_head_agent` hardcoded
   `start_game(2, …)`. Added `arena4` (mean final score / win rate / mean rank).
3. **~~Compute is not the bottleneck~~ — CORRECTED, and it was a sample-size
   artefact.** An earlier reading of "+8% for 15× sims" came from 48 games, where
   the config ordering *flipped between seeds*. At 500 games on both seeds,
   15× sims is worth **~+24%** (5.44 → 6.77 score, 24.4% → 46.0% win rate) and
   the ordering is stable. Two conclusions followed: compute does scale, and
   **n=48 cannot resolve differences of this size**, which is why every claim
   since is made at n≥400 on two seeds.
4. **The leaf evaluation is the ceiling.** Its 19 constants were extracted from
   `PlayerState::get_eval` into `eval::LeafWeights`; the extraction was verified
   to reproduce the previous head-to-head exactly (190–203, 7 draws, seed 202) —
   which caught a transcription bug that silently drifted results to 198–194.
   A coordinate-descent tuner (`tune`) fits them against real 4p play.
5. **Correlation with outcomes ≠ usable by a search.** `eval-fit` scored the
   rejected bag-aware evaluator *best* on sign agreement (86.2%) while it lost
   9%–48% in play. Correlation is necessary, not sufficient.
6. **Rejected: bag-aware expected-final-score.** Capping each colour's claim by
   *current* frontier (~0–4 cells early) collapses its minimum back to banked VP,
   so the forecast never fires. Kept in `eval.rs`, off by default, documented.

Correctness bugs fixed, each with a regression test:
- Game-end treasure check was `== 2`; the rule is "one or two". A green trader
  takes treasures in batches, so the count could jump 4 → 1, skip 2, and the
  game never ended.
- Null-move pruning issued `Action::Pass` in forced-conflict sub-states where it
  is illegal. `apply` failed, `AppliedMove` dereferenced the *unchanged* state,
  the `same_player_continues` guard read the wrong state, and the "null" search
  ran on the same position negated — a bogus `value >= beta` silently pruned the
  best move. T&E has no null move (`Pass` spends one of the two actions in a
  turn); now disabled.

Test-suite defect fixed: `TnEGame::new()` is `SystemTime`-seeded and was used by
47 tests, so `test_generate_move` failed **3/60 runs on unmodified code**. Test
builds now get a fixed seed via `cfg(test)`.

**Value-signal fix (2026):** the two-player utility was still effectively
*binary* — the squash divided by the mean absolute deviation, so for two
players `(raw_i − mean)/mad ≡ ±0.5` and every non-tied leaf mapped to the same
two values (≈0.12/0.88). The search had no gradient. Replaced with a
**fixed-scale squash** (`DomainEvaluator::utility_vector`, scale = 100). The
"0–12 → ~57% vs Negamax d1" figure this fix was credited with is **retracted**
— it rested on 28 games and is superseded by the 500-game ladders.

### A. Search correctness & representation  → M1
- [x] A1 Turn/round-aware horizon: never cut mid-turn, honour
      `same_player_continues` (tree search + rollouts).
- [ ] A2 Chance handling for tile draws (determinization / chance nodes).
- [x] A3 Tactical unit tests: 94 covering war, revolts, treasures, monuments,
      termination, legality and determinism.
- [x] A4 `SearchReport`, Wilson CIs, time/sims budget manager, `arena4`.

### B. Evaluation  → M2
- [~] B1 Graded leaf value (fixed-scale squash); calibration to self-play data still TODO.
- [x] B2 Rollouts — **tested and REJECTED** (400 games × 2 seeds). A short
      rollout loses by ~5 SE, a deep one is a wash. Keep `depth_cap = 0`;
      the rollout policy is `prior_weights`, too crude to beat the static
      evaluation. Do not revisit without new prior evidence.
- [ ] B3 Feature set (kingdoms, temples, treasures, monuments, conflict, bag).

### C. Priors  → M2
- [~] C1 One-ply shallow-lookahead priors implemented (`shallow_depth`, opt-in);
      full-board lookahead is too slow at every node, so it must be depth-limited.
- [x] C2 ε-floor and per-kind top-K diversity are implemented (`best_by_kind`
      in `expand`); re-tuning remains part of B3.

### D. Learning (NN, GPU)  → M3
- [ ] D1 Self-play data pipeline.
- [ ] D2 Policy+value NN (Rust burn/candle, or Python trainer + Rust inference).
- [ ] D3 Supervised bootstrap → AlphaZero-lite self-play training.
- [ ] D4 Integrate net into PUCT (CPU inference; GPU training).

### E. Ladder & tuning  → M4/M5
- [x] E1 `head-to-head` with Elo + 95% Wilson interval, `arena4` (4p ladder,
      mean score / win rate / mean rank), and `eval-fit` (paired evaluators).
- [~] E2 Tuning: `--scale`, `--max-children`, `--sims`, `--shallow-depth` knobs.
- [ ] E3 Regression gate vs previous checkpoint.

### Milestones (rewritten for 3–4p — see `PRD-AI-STRENGTH.md` §7)
- [x] M1 Rules engine correct; agent plays 3–4p, no illegal moves, no
      degenerate games; beats Random ~10:1 on score (0.52 vs 5.44–6.77).
- [ ] M2 Beat Random **and a 4p reference agent** at a stated margin, n≥1000 per
      cell, two seeds. (The old 2p Negamax rungs are unreachable — alpha-beta
      negates on seat change and does not play this game.)
- [ ] M3 Eval calibration: a leaf value whose correlation with final margin
      translates into measurable playing strength. **Everything is blocked
      behind this** — compute scales only +24%, rollouts add nothing because
      there is nothing better to sample.
- [ ] M4 NN agent beats the heuristic agent ≥60% head-to-head.
- [ ] M5 Push to plateau; strongest agent becomes the reference for map work.

**Highest-value small remaining item: E3, a regression gate.** Nothing currently
prevents a silent strength regression, and several nearly shipped this session.

### Measured ladder — 2p, seed 202, 400 games, engine d3 vs Negamax d2
> ⚠️ **Superseded.** Recorded 2026-10-10 *before* the bug campaign. The rules
> fixes changed scoring and game length, so these figures describe a game that
> no longer exists. Retained only to show what the corrected harness measured
> at the time; re-measure before quoting any of them.

| evaluator | result | 95% CI |
|---|---|---|
| incumbent `get_eval` | 190–203 (7 draws) = **48.4%** | 43.5–53.3% |
| + bag-aware term @0.05 | 50.9% | 46.0–55.7% |
| + bag-aware term @0.15 | 46.4% | 41.5–51.3% |
| + bag-aware term @0.40 | 45.4% | 40.6–50.3% |
| bag-aware term alone | 35–363 = **9.0%** | — |

No blend beats the incumbent; all intervals overlap it.

### Measured ladder — 4p (`arena4`, seed 7, 48 games)
> ⚠️ **Superseded** — same reason. Note that even here only *within-run* relative
> metrics mean anything; absolute scores are not comparable across a rules change.

| agent | mean score | win% | mean rank |
|---|---|---|---|
| PUCT 100 sims | 5.60 | 31.2% | 1.15 |
| PUCT 400 sims | 5.67 | 31.2% | 1.00 |
| PUCT 1500 sims | **6.04** | 37.5% | 0.90 |
| Random | 0.12 | 0.0% | 2.96 |

15× the compute buys +8% score: the search is eval-bound, not compute-bound.

### `eval-fit` (60 paired games) — correlation vs actual play strength
| evaluator | r vs real margin | sign agreement |
|---|---|---|
| true score (control) | +0.879 | 84.5% |
| incumbent `get_eval` | +0.895 | 84.5% |
| `modern_value` (rejected) | +0.867 | **86.2%** |
| `expected_final` (rejected) | +0.852 | **86.2%** |

The two rejected evaluators order positions *best* and play *worst*.

### CLI
`selfplay` · `head-to-head` (2p, CI) · `arena4` (4p ladder) · `eval-fit` ·
`tune` (coordinate descent on `LeafWeights`) · `seat-bias` · `diag` ·
`eval-maps` · `perft` · `play --players N --seat S --sims K` · `test`



## Phase N — Neural agent  (docs/neural-agent.md)  ⬅ ACTIVE

Added 2026-10-10 because every measurement above says the heuristic search is
**evaluation-bound**: 15× the simulations buys +24% and then flattens, rollouts
add nothing because there is nothing better to sample, and the leaf evaluation
cannot be tuned because the objective is too noisy. Learning the value function
is the only lever that addresses the actual constraint.

- [x] N1 `features.rs` — 243-feature perspective-normalised state vector.
- [x] N2 `nn.rs` — hand-rolled MLP, binary weight format, header checked on load.
- [x] N3 `az.rs` — MCTS-maxⁿ, NN priors + values blended with the hand evaluator
      by `alpha`, subtree retained between plies keyed on a full identity hash.
- [x] N4 `replay.rs` + `gen.rs` — flat replay format, 32-core self-play, shards.
- [x] N5 `train/train.py` — GPU trainer; policy cross-entropy over the recorded
      legal moves, MSE on the graded utility vector, BCE on win, regression on
      the mover's own final score.
- [x] N6 `nnladder` — 4p strength gate with two weight files on the board at once.
- [x] N7 First iteration trained and measured. **Result: the network is weaker
      than the hand-written evaluator at 4 000 games, so the shipped agent uses
      the evaluator.** Full evidence in [`neural-agent.md`](../neural-agent.md).
- [x] N8 First long run (2026-10-11): ~6 h, 12 000 games, 4 iterations, with
      TD(λ) targets and a league of opponents. **The network overtook the
      hand-written evaluator** — ~+0.4 mean score per seat and 0.25 rank
      positions, consistent across both seat pairs — and then **plateaued**
      (4.79 / 4.79 / 4.81 across the last three iterations). Full table in
      `neural-agent.md`.
- [ ] N9 Break the plateau. The 2026-10-11 run says more iterations at the same
      size do not pay; the untested levers are capacity (a wider network),
      simulations per move, and features the current 193 do not carry. Run an
      ablation on one of these before another long run, so the next budget buys
      an attributed improvement rather than a fifth flat data point.

### N7 measured outcome (2026-10-10)

Two results, both with paired seats on identical boards, 240 games, seed 21:

1. **The new search is the strongest agent in the repo.** `az` (hand-written
   value) 400 sims beat the legacy `puct` 400 sims on mean score (4.62 vs 4.42),
   top finishes (55.4% vs 44.6%) and mean rank (1.44 vs 1.55), in both seat
   pairs.
2. **Compute scales again.** `az` at 1600 sims beat `az` at 400 sims by +0.55
   mean score and about half a rank. The legacy figure was +24% for 15×; the
   difference is the retained subtree and a per-simulation horizon at a turn
   boundary rather than 2.7 node expansions per simulation.
3. **The network is not usable yet.** Six candidate uses were measured
   (utility value, win-head value, α = 0.25, priors only, and the network at 4×
   the simulations) and every one lost to the plain hand-written evaluator. The
   network's value correlates 0.71–0.73 with the realised margin; the evaluator's
   was ~0.9. A search is only as good as its leaf value. This is a data-volume
   problem, not a defect: the pipeline is unbiased (the value target is the true
   game outcome) and the loop is correct.

Bugs the pipeline caught while being built, each now covered by a check:

- `Net::forward` returned the policy logits by `mem::take`-ing them out of the
  scratch buffer, which drained it: the *second* inference in any process wrote
  into a zero-length vector and panicked. A hand test on a 6-game replay found
  it before any real data existed.
- The selection loop broke out of the descent as soon as it reached a node with
  a cached value, so after the first descent the tree froze and every later
  simulation re-evaluated a shallow node. It looked like a legitimate search and
  played ~1.7 points worse than the legacy PUCT.
- `c_puct_base` defaulted to 25 000. The exploration term is `cb·√P·N/(n+1)` and
  `N` is *cumulative* visit count, so with the tree retained between plies the
  term swamped `Q + c_puct·P·√N/(1+n)` and the search went breadth-first:
  ~48 node expansions per simulation instead of ~1, and 242 µs/sim against 50 µs
  for a shallower legacy search. At 0 it picks the same opening move as the
  legacy agent, with 103 of 200 visits on it.
- The replay writer never filled `GAME_INDEX`, so every record claimed to be from
  game 0. The trainer's holdout then split *within* games and the first training
  run silently fitted 513k records of nothing. The trainer now refuses to run.
- The feature vector's padding branch for inactive seats was one element wider
  than the live branch, so its length depended on which seat was to move.

Do not start until M4/M5.
- [ ] Rivers (thin/connected), not lakes; **keep** one 2×2 water square.
- [ ] Temple min Manhattan distance **4**.
- [ ] Re-tune counts/scaling; re-enable `eval-maps` with the strong agent + gate.

## CLI / docs

- [x] `selfplay`, `head-to-head`, `seat-bias`, `diag`, `eval-maps`, `perft`, `play`.
- [ ] Record measured ladder/Elo in PRD/README after each milestone.

## Definition of done (current focus, AI strength)

- The strongest ladder rung achievable, with reproducible per-opponent win rates
  and Elo, no regressions vs previous checkpoint.

---

# Phase X — Procedural maps & balance evaluation (2026-11) ⬅ ACTIVE

Scope decisions taken 2026-11-03:

- **4 players only.** No 2p/3p map evaluation. The shipped net is 4p-trained;
  don't pretend it generalises.
- **Hidden hands on.** Evaluation agents run `AzConfig::hide_hands = true`, so the
  measuring instrument can only use what a human could know.
- **Map quality is measured, not assumed.** Seat/order effects and agent quirks
  are separated from map effects before any map is called unbalanced.
- PRD 004 is the reference for intent; this section is the authoritative plan
  where the two differ.

Two facts drove this phase:

1. `eval-maps` passed one agent config, so the "rotate agents through seats" step
   was a no-op, and it used the legacy PUCT agent (no net, no hidden-hand
   handling), not the shipped `az` agent.
2. Three of the five "quality" inputs carried no signal: `opening_diversity`
   is ~1.0 by construction, `scoring_diversity` is near-constant and
   `interaction` saturates at 3 conflicts/game. The fairness gate also ran on
   absolute seat index while seat 0 is not necessarily the starter.

### Status at a glance

| phase | state |
|---|---|
| X1 measurement | **done** — shipped `az`, hidden hands, seat blocks, order-based fairness, new metrics |
| X2 generator + static sieve | **done** — mirror symmetry, spacing 4, 4·np slots, connectivity, `MapGeometry` |
| X3 MAP-Elites | **done** (optional self-play second pass open) |
| X4 controls | **done** — rulebook verdict + end-rule A/B + PUCT instrument |
| X5 decisions | **done** — rulebook verdict, portfolio screened and promoted, recommendation recorded |

### Headline finding

The rulebook board is **not** turn-order balanced at 4p with the current agent:
+7.7pp starter advantage and a monotone score-margin gradient from +0.33 to
−0.49. A mirror-symmetric generated board is flat on the same harness. The
official board can therefore be treated as a *known-bad control*, not the
reference.

## X1 — Measurement first  (arena)

- [x] `eval-maps` drives the shipped agent (`az`, net, `hide_hands = true`), not
      legacy PUCT. PUCT remains available via `--seats puct:...`.
- [x] **Order-based metrics.** Report win rate by turn-order offset from the
      starter (`(seat − start_seat) mod np`), not by absolute seat. The starter
      is order 0. Gate on the order rates.
- [x] **Common random numbers.** Play games in blocks of `np`: one bag seed per
      block, forced starter `0..np-1`, agent configs rotated by the same offset.
      Identical bag across the block, so the only difference is who starts.
      `--single-start` disables it for comparison.
- [x] Fix `first_player_advantage` (it was `win_rate[0] − expected`, but seat 0
      is not the starter). Report `starter_advantage = starter_win_rate − 1/np`.
- [x] Replace dead quality metrics:
      - opening entropy in **bits** + `distinct_openings` (no bogus normalisation)
      - winner-margin by seat and `score_spread`
      - `lead_change_rate` and `comeback_rate` from per-quarter leader samples
      - `strategy_entropy` over winning profiles (bottleneck colour, treasures,
        monuments)
- [x] Gate: reject only on order-rate CI disjoint from `1/np ± margin`
      (Wilson), or on cross-budget instability. Margin in **percentage points**
      of the expected rate, so the same number means the same thing at any np.
- [~] `--min-games` stays at 40 so screening can run; `docs/map-harness.md`
      states the sample size each claim needs (290 games/seat for 5pp).
- [x] Added `--seats`, `--net`, `--determinizations`, `--show-hands`,
      `--single-start`, `--maps-file`, `--include-controls`, `--gate-margin`.

## X2 — Static sieve + honest generator  (maps)

- [x] **Static geometry score** computed from `MapSpec` alone, no search:
      temple spread per quadrant, spawn-slot spread, minimum temple spacing,
      river degree histogram, exactly one 2×2 pond, land-component coverage by
      temples, per-temple free-neighbour count. Normalised 0..1.
- [x] Generator rewrites:
      - rivers are **one connected waterway** (forks allowed, disconnected arms
        and floating ponds rejected by a hard `river_components == 1` check);
        thin walks (degree ≤ 3, at most 2 joints), not lakes;
      - exactly one 2×2 water square, carved into a bend;
      - temples at **Manhattan distance 4**, stratified per quadrant and
        mirrored 180° so no quadrant is temple-rich;
      - `opening_leader_slots ≥ 4·np`, every temple has ≥ 2 free neighbours;
      - `MAX_TEMPLES` enforced; treasure count follows the rulebook (10).
- [x] Deterministic and per-player-count independent: same seed ⇒ same map
      sequence regardless of `np` (tested).
- [x] Returns exactly `count` maps by filtering a fixed candidate stream.

## X3 — Search the map space  (MAP-Elites)

- [x] `search-maps` CLI: MAP-Elites over a small behaviour space
      (temple density × river density × temple clustering). Mutations: move a
      mirrored temple pair, add/remove a river cell, re-carve the pond.
- [x] Fitness: static geometry score. Elites are a **portfolio**, not one winner.
- [ ] Optional second pass: run `eval-maps` on the elites only, and feed the
      observed fairness back into the elite score. Static screening currently
      clears ~0.3% of candidates (5,000 iterations → 21 elites), so self-play
      is already spent on a handful.

## X4 — Controls before verdicts  (the official map)  ⬅ IN PROGRESS

- [x] Run the same agent, same seeds, same blocks on:
      1. the rulebook map,
      2. a synthetic symmetric map,
      3. a deliberately lopsided map.
- [x] If the order bias appears on the symmetric map too, it is turn order or
      the engine, **not** the map. Report order rates, starter advantage and
      score margins for all three.
- [~] Only after the control is clean does the rulebook map get a verdict.

### Findings — control run 1 (2026-11-03)

`runs/best.bin`, 4p, `--sims 100`, hidden hands on, seat blocks on, 480
games/map, `--seed 42`, `--stage screening`. Win rate is by turn-order offset
from the starter; margins are final score minus the field mean.

| map | order 0 | order 1 | order 2 | order 3 | starter adv | margin 0→3 | verdict |
|---|---|---|---|---|---|---|---|
| **rulebook** | 0.327 | 0.317 | 0.206 | 0.150 | **+7.7pp** | **+0.33 → −0.49** | order effect |
| generated symmetric (480, seed 42) | 0.212 | 0.267 | 0.271 | 0.250 | −3.8pp | −0.06 → −0.05 | flat |
| generated symmetric (960, fresh seed) | 0.250 | 0.270 | 0.260 | 0.220 | +0.0pp | −0.0 → −0.1 | flat, confirmed |
| lopsided 16x10 (invalid: 5 ponds) | 0.275 | 0.277 | 0.221 | 0.227 | +2.5pp | +0.16 → −0.21 | re-run |
| lopsided 14x11 (clean) | 0.250 | 0.310 | 0.250 | 0.200 | +0.0pp | −0.0 → −0.2 | flat |

**The rulebook map's score margins are significant on every turn-order
position** (95% bootstrap CIs exclude 0; the last seat scores ~0.8 points below
the second). The symmetric map's four margin CIs all contain 0.

The gate did *not* reject the rulebook map at `--gate-margin 0.08`: order 0's
Wilson CI is [0.287, 0.370] and order 3's is [0.121, 0.185], both still
overlapping `0.25 ± 0.08`. **An 8pp margin is too lenient to catch an 8pp
effect at n≈480**; the margin is now documented as a policy knob, and the report
should gate on margins as well as win rates.

What is *not* the cause:

- **Temple quadrant spread.** Rulebook and symmetric maps both score 0.33.
- **Asymmetry per se.** The clean lopsided map (all temples on one side) is
  flat: 0.25/0.31/0.25/0.20, starter +0.0pp, margins −0.0 → −0.2.

What the rulebook map has that none of the generated maps have:

| property | rulebook | generated symmetric | lopsided clean |
|---|---|---|---|
| land regions with temples | **4** | 3 | 2 |
| opening leader slots | **33** | 26 | 26 |
| mean nearest-temple distance | **5.2** | 4.2 | 4.1 |
| river joints | 2 | 2 | 2 |

Best remaining hypothesis: with **four temple-bearing land regions and four
players**, the first player claims the best region and the rest are pushed into
worse ones. Generated maps have 2–3 regions, so there is less to race for. This
needs a targeted experiment (maps matched on region count) before it is a
claim; right now it is one data point per level.

The symmetric map was re-run on a fresh validation seed at 960 games
(±2.5pp/seat) and stayed flat: 0.250 / 0.270 / 0.260 / 0.220, starter +0.0pp,
margin −0.0 → −0.1. One seed is no longer the explanation.

Caveat: that control map (`map-0109`) was generated before the river fix and has
two river components, so it is not a legal board under the current constraint.
The flat result stands as evidence about *symmetric* boards, but the portfolio
below uses the corrected one-component generator.

### Instruments — separating map from agent

A learned preference for seat 0 **cannot** by itself produce the order gradient:
games are played in blocks where every seat starts exactly once, so across a
block seat 0 sits at order 0, 1, 2 and 3. Any fixed per-seat bias contributes
equally to all four cells and cancels. The same holds for the starting hand,
which is dealt to seats in fixed order but maps to a different order position in
each game of the block.

The one channel that survives is **starter conditioning**: the feature vector
contains `me == start_player`, so the net can play differently when it knows it
moves first. That is a legitimate mechanism, not a confound — but it means "map
effect" and "agent exploit" must be separated with a second instrument.

### A/B result — truncated round vs opening

Rulebook map, `runs/best.bin`, 100 sims, hidden hands, seat blocks, 480 games,
seed 42. Only the end rule differs.

| end rule | order 0 | order 1 | order 2 | order 3 | starter adv | margin 0→3 | moves |
|---|---|---|---|---|---|---|---|
| end at turn boundary (off) | .327 [.287,.370] | .317 [.277,.360] | .206 [.172,.245] | .150 [.121,.185] | **+7.7pp** | +0.33 → −0.49 | 186.3 |
| finish the round (on) | .267 [.229,.308] | .319 [.279,.362] | .250 [.213,.291] | .165 [.134,.200] | **+1.7pp** | +0.26 → −0.47 | 190.7 |

Flag-off reproduced control run 1 exactly (rates, margins, moves, conflicts),
so the harness is deterministic.

**The curve goes partly flat, and the split is clean:**

- The **starter advantage collapses**, +7.7pp → +1.7pp, i.e. from outside the
  noise band to inside it. The first player's edge was mostly the extra turn
  granted when the round was truncated.
- The **last-seat penalty survives**: order 3 moves only .150 → .165, its CI
  [.134, .200] still sits below the 25% band, and its margin barely moves
  (−0.49 → −0.47). Equal turn counts do not fix it.
- Order 2 improves (.206 → .250, CI now overlaps 25%) and order 1 is unchanged.

So the imbalance is **two effects**, not one:

1. an end-of-game truncation that pays the early seats an extra turn — fixed by
   `finish_round`;
2. an opening-order effect that still penalises the last seat by ~8–9pp with
   equal turns — this is what a setup auction would target.

Instruments used on the rulebook map, same seeds, same blocks, 480 games:

| instrument | what it tests |
|---|---|
| `az` + net, `--finish-round` off | baseline (reproduces control run 1) |
| `az` + net, `--finish-round` on | is the gradient the truncated last round? |
| `puct:200` (hand evaluator, no net) | is the gradient a learned-net artefact? |

All three have now run; the PUCT result is below.

PUCT result (480 games, same blocks): order rates **0.285 / 0.321 / 0.208 /
0.185**, starter +3.5pp, margins **+0.35 / +0.86 / −0.55 / −0.67**, all four
bootstrap CIs excluding 0. A non-learning agent with no seat features reproduces
the asymmetry, so it is **not** a learned seat preference. Caveat: legacy PUCT
is perfect-information, so this is not a like-for-like agent comparison — only a
clean "no net, no seat conditioning" instrument.

### Verdict on X4

The rulebook map is **not** turn-order balanced under either end rule. With the
fixed round it is closer (+1.7pp starter) but still not flat (last seat −8.5pp
relative to 25%). The generated mirror-symmetric boards are flat under both
checks at 960 games on a fresh seed.

Per instruction, **no new mechanism (auction, komi, bidding) was implemented**.
The auction remains the planned next experiment for the residual opening-order
effect; the measurement harness is ready for it.

### `finish_round` rule flag

`TnEGame::finish_round` (default `false`, serde-defaulted so old dumps load)
applies to **both** end conditions:

- bag exhaustion: hands refill as far as the bag allows and play continues;
- `≤ 2 treasures` remaining: claiming the last treasures mid-round does not end
  the game immediately.

In both cases the game ends only when the starter is next, so every seat gets
the same number of turns. The old rule truncates the round at the turn boundary
where the condition fires. Exposed as `eval-maps --finish-round`; pinned by four
tests (1 turn vs 4 turns, for each end condition).


### Generator v2 — river graph (2026-11-03)

The first generator collapsed every map to one mirrored serpentine. Replaced:

- **1–3 separate main rivers**, each a self-avoiding 4-connected walk (so two
  rivers in separate corners happen);
- optional **confluence** (L-connector between the closest cells of two rivers);
- optional **tributary** (short branch off an existing river);
- optional **delta** (two arms leaving one junction);
- **ponds** are widenings of a bend/junction (fill the fourth cell of a 3-of-4
  corner), 1–2 per map, never floating;
- stubs shorter than 8 cells are dropped, surplus 2×2 water is thinned without
  disconnecting a river;
- **temples: 6–14 scaled by area** (restored), spacing 4, stratified by quadrant,
  **no mirroring**;
- constraints: 1–3 components, each ≥ 8 cells; water in `0.8·(w+h) .. 1.8·(w+h)`;
  1–2 ponds; degree ≤ 4; `4·np` slots; every land region ≥ 6 cells has a temple;
  temple quadrant spread ≤ 0.5 (the seat-balance proxy that replaces mirroring).

Measured over 20k random candidates: **17.1% accepted** (was 4.0% with the
one-walk rules). River components among accepted maps: 1 river 3099, 2 rivers
307, 3 rivers 15. So three separate rivers are legal but rare; the `rivers`
behaviour bin for 3 is mostly empty.

New portfolio (40k MAP-Elites iterations, seed 1): 12 elites, rivers 1–2,
temples 8–12, ponds 1–2, joints 3–6, sizes 13–16 × 8–11. Rendered examples:
`docs/maps/gen-a-1river.png`, `gen-b-2rivers.png`, `gen-c-2rivers-1pond.png`.

### Why every elite was vertical (fixed)

Generation is ~60% horizontal, but the static score preferred vertical rivers
(mean 0.8312 vs 0.8108 over accepted maps). A vertical river leaves two wide
land regions at the sides, so temples keep more free neighbours and the
`temple_slots` term scores higher. MAP-Elites keeps the best map per cell, so
vertical won almost every cell, and no mutation flips orientation.

Fix: **orientation is now a behaviour axis** (up/down vs left/right), so the
grid is 4 × 4 × 3 × 2 = 96 cells and the portfolio must contain both. Current
result: 18 elites, 8 horizontal / 10 vertical, including two-river horizontal
and vertical pairs. Renders: `docs/maps/gen-h-horizontal.png`,
`gen-i-2rivers-horizontal.png`.

**Branches no longer stop in open land.** Tributaries now enter from a board
edge and run until they join the existing course (BFS through open land, staying
clear of the water until the junction); inland branch tips are pruned; and
`is_playable` rejects any map with an inland dead end
(`river_inland_dead_ends == 0`). Every water path is therefore edge-to-edge or
edge-to-junction, which is what makes the shapes read as rivers.

Three more shape rules came out of the same review:

- main rivers start on an **interior** column/row, so they cross the land
  instead of hugging the side border;
- intermediate river cells never sit on the board edge, for both tributaries and
  spawned rivers;
- the L-shaped `join_components` connector was removed — it produced straight
  border-hugging joins. Confluences now happen only when a tributary actually
  reaches a river, or when two main rivers cross.

**Exactly one pond.** Two ponds could sit next to each other and read as a 2×3
lake, and a 2-wide corridor is a chain of 2×2 blocks. `MAX_PONDS` is now 1, which
also removes 2-wide corridors (any 2-wide run of length ≥ 3 contains ≥ 2 blocks).
The single pond is still guaranteed for the water monument.

**Portfolio de-duplication.** Adjacent behaviour cells were holding the same
parent with one cell moved, so two "different" elites could look identical. The
search now keeps the best map per layout and then enforces a minimum layout
distance of **14 cells** (river + temples) between portfolio entries. Result:
**19 visually distinct elites**, rivers 1–3, all orientation combinations, no
inland dead ends, one pond each, minimum pairwise layout distance 14.

Known property: two elites can still share one *whole* river while differing
elsewhere, because the filter measures total difference. A component-level check
(reject if any river is identical to one already in the portfolio) is the fix if
that matters.

Renders: `docs/maps/final-1riv.png`, `final-2riv.png`, `final-3riv.png`.

**`spawn_river` mutation added.** It draws an edge-to-edge path with a
randomised BFS through cells that are not water, not temple, and not adjacent to
the existing course, so the new river is a separate component that still enters
and leaves the board. This is what makes the `rivers = 3` cells reachable at
all; before it, no mutation could create a new component.

### Portfolio v3 — 19 elites, screening (2026-11-03)

Current generator (one pond, thin channels, no inland dead ends, ≥14-cell layout
separation). 60 games/map, 100 sims, seed 42, hidden hands.

| rank | map | size | rivers | total | fair | qual | order-win | note |
|---|---|---|---|---|---|---|---|---|
| 1 | elite-b20b | 14×11 | VH | .884 | .933 | .811 | .28/.23/.28/.20 | |
| 2 | elite-a9a8 | 13×10 | V | .859 | .933 | .747 | .25/.25/.30/.20 | |
| 3 | elite-acc1 | 15×8 | H | .846 | .911 | .749 | .27/.18/.23/.32 | |
| 4 | elite-b513 | 14×11 | VV | .842 | .889 | .773 | .33/.18/.23/.25 | |
| 5 | elite-7551 | 13×10 | V | .834 | .889 | .752 | .20/.27/.33/.20 | |
| 6 | elite-6800 | 13×10 | V | .830 | .889 | .742 | .33/.30/.20/.17 | |
| … | | | | | | | | |
| 17 | elite-296d | 14×11 | HH | .770 | .756 | .792 | .43/.23/.23/.10 | |
| 18 | elite-bd59 | 14×11 | VV | .768 | .756 | .787 | .43/.35/.07/.15 | **gated out** |
| 19 | elite-fa27 | 14×11 | H | .761 | .756 | .769 | .42/.23/.07/.28 | **gated out** |

The two rejected maps are exactly the ones with a large starter advantage
(+18pp / +17pp), so the gate is doing its job even at n=60.

Top 4 promoted to 480 games: `b20b`, `a9a8`, `acc1`, `b513`.

### Portfolio v3 — 480-game verdict (2026-11-03)

480 games each, 100 sims, seed 42, hidden hands.

| map | rivers | total | fair | qual | starter | order-win | margin 0→3 | verdict |
|---|---|---|---|---|---|---|---|---|
| elite-b513 | VV | **.885** | .947 | .792 | +4.0pp | .290/.258/.227/.225 | +0.27 → −0.25 | order-0 edge |
| elite-b20b | VH | .884 | .942 | **.798** | +4.4pp | .294/.252/.237/.217 | +0.23 → −0.15 | order-0 edge |
| **elite-acc1** | H | .874 | **.953** | .755 | **−3.5pp** | .215/.271/.273/.242 | −0.05 → −0.06 | **flat** |
| elite-a9a8 | V | .856 | .914 | .768 | +6.5pp | .315/.240/.246/.200 | +0.16 → −0.12 | starter edge |
| *rulebook* | 2 | .838 | .867 | .796 | +7.7pp | .327/.317/.206/.150 | +0.33 → −0.49 | sloped |

**`elite-acc1` is the only board whose four score-margin CIs all contain 0**
(−0.05 [−0.18,+0.07], +0.05 [−0.06,+0.16], +0.06 [−0.06,+0.17],
−0.06 [−0.18,+0.07]) and whose starter advantage is negative (+3.5pp against the
starter). It also has the highest fairness (.953), the most conflicts (28.5) and
the best lead-change/comeback rates (.76/.48). Its quality score is the lowest
of the four only because strategy entropy is lower (.76).

`b513` and `b20b` score higher overall and are livelier, but each has a real
order-0 advantage (margin CI excludes 0). `a9a8` is the worst on fairness
(+6.5pp starter).

**Recommendation:** `elite-acc1` as the balanced board; `b513` as the livelier
alternative with a small first-player edge.

Renders: `docs/maps/winner-acc1.png`, `winner-b513.png`.

### `finish_round` on the built-in boards (2026-11-04)

Same maps, same seeds and blocks, 480 games, only the end rule differs.

| map | rule | starter | order-win | margin 0→3 | fair | total |
|---|---|---|---|---|---|---|
| twin-bends (b513) | off | +4.0pp | .290/.258/.227/.225 | +0.27 → −0.25 | .947 | .885 |
| twin-bends (b513) | **on** | **+1.7pp** | .267/.246/.240/.248 | +0.24 → −0.23 | **.978** | **.902** |
| the-fork (a9a8) | off | +6.5pp | .315/.240/.246/.200 | +0.16 → −0.12 | .914 | .856 |
| the-fork (a9a8) | **on** | **+1.9pp** | .269/.246/.240/.246 | **+0.10 → −0.10** | **.975** | **.894** |

Both improve. `the-fork` becomes **fully flat**: starter +1.9pp and all four
score-margin CIs contain 0 (−0.10 [−0.03,+0.24], +0.05, −0.05, −0.10). `twin-bends`
becomes flat on *win rates* but keeps a first-vs-last score-margin gap
(+0.24 vs −0.23, both CIs excluding 0), so the first seat still scores better
even when it does not win more often.

With `finish_round`, `the-fork` is the best-balanced board measured so far; `twin-bends`
stays the livelier one (more conflicts, higher quality) with a residual scoring
edge for seat 0.

### Portfolio v2 — 32 elites, screening (pre-branch-fix boards)

32 elites from the river-graph generator + orientation + spawn_river. 60
games/map, 100 sims, seed 42, hidden hands; none gated out (n=60 gives ±5.6pp).

| rank | map | size | rivers | total | fair | qual | order-win | moves |
|---|---|---|---|---|---|---|---|---|
| 1 | elite-3bcb | 16×10 | H | .876 | .956 | .756 | .27/.27/.22/.25 | 187 |
| 2 | elite-f2e1 | 16×10 | V | .874 | .933 | .785 | .20/.30/.30/.20 | 191 |
| 3 | elite-8cff | 16×10 | H | .874 | .911 | .818 | .27/.18/.27/.28 | 192 |
| 4 | elite-f316 | 16×10 | VHH | .866 | .933 | .766 | .20/.27/.30/.23 | 176 |
| 5 | elite-349b | 16×10 | VVV | .863 | .933 | .757 | .27/.27/.27/.20 | 184 |
| 6 | elite-ad7e | 16×11 | V | .860 | .933 | .750 | .23/.27/.30/.20 | 197 |
| 7 | elite-ee78 | 16×10 | V | .859 | .933 | .748 | .30/.22/.20/.28 | 203 |
| 8 | elite-4e2d | 16×10 | H | .857 | .889 | .809 | .33/.25/.20/.22 | 191 |
| 30 | elite-e0b4 | 16×10 | V | .784 | .800 | .759 | .30/.30/.30/.10 | 193 |
| 31 | elite-24fa | 16×10 | VH | .777 | .778 | .776 | .20/.42/.25/.13 | 186 |
| 32 | elite-0a6b | 16×10 | VVV | .757 | .756 | .759 | .23/.43/.13/.20 | 189 |

Three-river boards are not uniformly bad: one VVV ranks 5th, another is last.
At n=60 that spread is mostly noise, so four survivors (top 3 + the VVV at rank
5) were promoted to 480 games.

### Portfolio v2 — 480-game verdict (pre-branch-fix boards)

480 games each, 100 sims, seed 42, hidden hands. Rulebook control repeated for
reference.

| map | rivers | total | fair | qual | starter | order-win | margin 0→3 | verdict |
|---|---|---|---|---|---|---|---|---|
| **elite-f2e1** | V | **.886** | .953 | .786 | **+0.8pp** | .258/.265/.263/.215 | +0.06 → −0.11 | **survives** |
| elite-8cff | H | .862 | .897 | **.808** | +7.7pp | .327/.188/.254/.231 | +0.35 → −0.12 | order-0 edge |
| elite-349b | VVV | .845 | .894 | .770 | +5.4pp | .304/.298/.227/.171 | +0.29 → −0.32 | sloped |
| elite-3bcb | H | .836 | .886 | .761 | +7.1pp | .321/.335/.177/.167 | +0.39 → −0.33 | sloped |
| *rulebook* | 2 | .838 | .867 | .796 | +7.7pp | .327/.317/.206/.150 | +0.33 → −0.49 | sloped |

`elite-f2e1` is the only board whose **four score-margin CIs all contain 0**
(+0.06 [−0.06,+0.18], +0.05 [−0.07,+0.18], −0.01 [−0.13,+0.12],
−0.11 [−0.23,+0.02]) and whose starter advantage is within noise. Its order
rates are 0.258/0.265/0.263/0.215, the last seat's CI [0.180, 0.254] just
touching 0.25.

Two things worth recording:

- **Static score does not predict balance.** `f2e1` had the *lowest* static
  geometry score of the four (.866) and the best measured balance; `8cff` had
  the highest (.960) and a clear order-0 advantage.
- **Three rivers are not automatically worse, but this one is sloped.** `349b`
  behaves like the rulebook (+5.4pp starter, margins +0.29 → −0.32), so shape
  diversity costs balance on this sample.

Renders: `docs/maps/survivor-f2e1.png` (16×10, 12 temples, one vertical river).

**Superseded:** the 12 elites and 3 promoted maps from before this change all

**Superseded:** the 12 elites and 3 promoted maps from before this change all
used the one-walk template. Their balance numbers are still valid as evidence
about those boards, but they are not a portfolio.

### Portfolio — screening (2026-11-03, superseded)

12 elites from the corrected generator (one connected river, `rc=1`, 2 joints).
60 games/map, 100 sims, seed 42, hidden hands. n=60 gives ±5.6pp per order cell,
so this is a shortlist only.

| rank | map | size | fair | qual | total | order-win | conflicts | moves |
|---|---|---|---|---|---|---|---|---|
| 1 | elite-f0db | 16×9 | .978 | .715 | .873 | .25/.25/.27/.23 | 27.2 | 200 |
| 2 | elite-6dec | 16×11 | .911 | .811 | .871 | .22/.30/.18/.30 | 26.8 | 198 |
| 3 | elite-8523 | 16×11 | .911 | .783 | .860 | .23/.30/.28/.18 | 22.4 | 184 |
| 4 | elite-daef | 16×9 | .933 | .740 | .856 | .30/.28/.22/.20 | 27.6 | 199 |
| 5 | elite-e582 | 16×9 | .911 | .768 | .854 | .27/.30/.18/.25 | 24.1 | 191 |

Nothing gated out at n=60, as expected.

**Composition of the portfolio:** 7 maps 16×11 and 5 maps 16×9; all 12 have one
river component and exactly 2 branch points; temples 8/10/12. The two branch
points are structural: the mirrored walk meets its mirror at the centre and the
detours form T-junctions there.

**Open decision — size.** Size varies because the locked spec allows 14–16 ×
8–11. That is legal, but it confounds cross-map ranking: a 16×11 board plays
longer than a 16×9. Options: (1) pin the shipped portfolio to 16×11, the
rulebook size; (2) keep size as a behaviour axis and rank within size. Not
decided; the promotion run below uses the mixed shortlist so the data exists
either way.

### Portfolio — promotion at 480 games (2026-11-03)

Top 3 from screening, 480 games each, 100 sims, seed 42, hidden hands. Same seed
as the rulebook control, so the tile-bag sequence is common across maps.

| map | size | order 0 | order 1 | order 2 | order 3 | starter | margin 0→3 | fair | qual | total |
|---|---|---|---|---|---|---|---|---|---|---|
| **elite-8523** | 16×11 | .281 [.243,.323] | .256 [.219,.297] | .244 [.207,.284] | .219 [.184,.258] | +3.1pp | +0.12 → −0.10 | .958 | .808 | **.898** |
| **elite-6dec** | 16×11 | .250 [.213,.291] | .294 [.255,.336] | .244 [.207,.284] | .212 [.178,.251] | +0.0pp | +0.05 → −0.14 | .942 | **.817** | .892 |
| elite-f0db | 16×9 | .265 [.227,.306] | .317 [.277,.360] | .221 [.186,.260] | .198 [.165,.236] | +1.5pp | +0.08 → −0.19 | .911 | .735 | .841 |
| *rulebook (control)* | 16×11 | .327 [.287,.370] | .317 [.277,.360] | .206 [.172,.245] | .150 [.121,.185] | **+7.7pp** | +0.33 → −0.49 | .867 | .796 | .838 |

**Reading**

- `elite-8523` is the only map whose **four score-margin CIs all contain 0** —
  no turn-order advantage detectable at n=480, and the highest total score. It
  is the recommended board.
- `elite-6dec` has the best gameplay metrics (quality .817, 27.8 conflicts, 200
  moves, 80% lead changes, 51% comebacks) and zero starter advantage, but a
  residual order-1 advantage (+0.15, CI excludes 0) and order-3 deficit
  (−0.14). Much smaller than the rulebook's, not gone.
- `elite-f0db` is 16×9 and the weakest of the three; its margins still show the
  order-1/order-3 pattern.
- All three beat the rulebook on fairness and on drama (lead changes, comebacks,
  conflicts) but are **less strategically varied**: strategy entropy 0.67–0.75
  vs 0.90 on the rulebook. More swing, fewer distinct winning shapes.

The recurring order-1 bump (also +0.86 margin under PUCT on the rulebook) is a
consistent second-player effect, not noise; order 3 is consistently the worst
seat. Neither is fixed by the generated boards.

**Recommendation:** ship `elite-8523` as the alternative board; keep `6dec` as
the "livelier but slightly sloped" option. Size decision (16×11 pin vs mixed)
still open.

Promotion run complete.

## X5 — Decisions

- [x] Re-test the rulebook map with the fixed harness.
- [x] Ship the best generated map(s) as an alternative board. Three boards are
      built in and selectable with `--map`: `twin-bends` (b513), `long-bend`
      (acc1), `the-fork` (a9a8), plus `default`. `b20b` was dropped by request.
      The old generator ids still work as aliases. List them with the `maps`
      command.
- [~] Record the harness numbers in `docs/` with seeds and budgets so the claim
      is reproducible. Control run 1 is recorded above; the harness method is
      in [`map-harness.md`](../map-harness.md).

## Non-goals for this phase

- 2p/3p balance evaluation (needs np-conditioned nets; separate project).
- Mixed-strength / restricted-play agent populations (design for it, don't ship
  it yet): keep `Agent4p` generic so a crippled evaluator can be added later
  without touching the harness.
- Nash averaging, PSRO, leagues, hierarchical Bayes. Overkill at hobby scale.
