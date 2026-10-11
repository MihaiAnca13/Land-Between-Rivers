# Implementation Plan

Tracks the PRD in `docs/prd/`. **Priority (2026 revision): AI strength first;
map generation/evaluation is deferred.**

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

- [x] N1 `features.rs` — 193-feature perspective-normalised state vector.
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
      the evaluator.** Full evidence in [`neural-agent.md`](neural-agent.md).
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

## Definition of done (current focus)

- The strongest ladder rung achievable, with reproducible per-opponent win rates
  and Elo, no regressions vs previous checkpoint. Maps only after that.
