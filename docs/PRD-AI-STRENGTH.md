# PRD — AI Strength (primary workstream)

Status: `ACTIVE`. Supersedes the strength ambitions in `003-ai-search.md`
(kept as the *v0 heuristic-PUCT* design). Map evaluation (`004`) is **deferred**.

> **The rules engine is now correct.** [`BUGS.md`](dev/BUGS.md) is fully worked —
> B1–B13 and A1–A4 closed, 94 tests. It held thirteen defects that silently
> changed final scores or game length (a unification tile awarding a point the
> rulebook forbids, the green trader taking one treasure where the rule says
> "all but one", 163 tiles in play instead of 153, the active player not choosing
> conflict order). **Every measurement taken before that campaign was against a
> different game** and is treated below as void.

## 1. Objective

Build the strongest practical Tigris & Euphrates agent we can, measured on a
fixed ladder. "Done" is not a single number — it is a monotonically improving,
measurable ladder pushed as high as compute allows.

- **Players: 3–4 primarily** (rulebook: *"A game for 3 to 4 players"*). 2p is
  retained only as a yardstick for the alpha-beta engine, which cannot play the
  real game (see §2).
- Determinism: fixed seeds + fixed budget ⇒ identical play.
- Legality: never plays an illegal move; never degenerates.

**Human strength is the goal.** There is no human benchmark wired up here yet
(§7), so every claim below is ladder-internal. Treat ladder progress as
necessary, not sufficient.

## 2. Architecture decision: PUCT for 3–4p, alpha-beta for 2p only

Alpha-beta is **wrong** for 3–4p, not merely weak. It negates on every seat
change, which asserts zero-sum; with 3–4 players each seat maximises its own
score, so the negation inverts the wrong objective. `EngineEvaluator` was also a
hardcoded `P1 − P2`. There is no correct alpha-beta for N players in general.

So: **the agent is PUCT**, and `IterativeSearch`/`Negamax` are retained only as
2p measuring sticks. This was missed until the 2026-10 review because all
existing measurement was 2p.

## 3. Current status (measured post-campaign, seed 7 and 999, 500 games each)

> **Superseded by the `az` search (2026-10-10).** The numbers below are the
> legacy `puct` agent and are kept for the record. The shipped agent is now
> `az` — MCTS-maxⁿ with a retained subtree and a turn-aware horizon — which
> beats `puct` head-to-head in paired seats on the same boards. The single
> biggest change is that **compute now scales**: 1600 simulations beat 400 by
> **+0.55 mean score and about half a rank position**, against +24% for 15× in
> the table below. See [`neural-agent.md`](neural-agent.md) §Results.
>
> The learned value network is implemented and trained. The 2026-10 historical
> run produced `runs/w1.bin`; the shipped `runs/best.bin` is a later 243-feature
> model shared with OnlineBoardGamers, so the old `w1` numbers are not a
> benchmark of the current weights. Measured 2026-12-06, 600 paired games at
> 400 sims: **+1.67 mean score edge per seat and 74.0% top finishes** against
> the hand-written evaluator. The evaluator remains the fallback when no
> checkpoint is loaded. `neural-agent.md` has the caveats and the next levers.

| agent (4p) | seed 7: score / win% / rank | seed 999: score / win% / rank |
|---|---|---|
| PUCT 100 sims | 5.44 / 24.4% / 1.24 | 5.55 / 26.2% / 1.17 |
| PUCT 400 sims | 5.95 / 29.6% / 1.06 | 5.99 / 29.6% / 1.08 |
| PUCT 1500 sims | **6.77 / 46.0% / 0.81** | **6.53 / 44.2% / 0.82** |
| Random | 0.52 / 0.0% / 2.89 | 0.51 / 0.0% / 2.92 |

2p yardstick, 400 games: engine depth 3 vs Negamax depth 2 = **50.0%
[45.1–54.9]** — a wash. The 2p ladder has not advanced and is no longer the
target.

**Compute scales: 15× sims is worth ~+24% score**, and the ordering holds on
both seeds. An earlier reading of "+8%" came from 48 games, where the ordering
flipped between seeds. That was a sample-size artefact, not a finding — and it
means *n=48 cannot resolve differences of this size*, which has governed the
methodology ever since.

## 4. What was tried and rejected (do not redo these)

Each was implemented, measured on held-out data, and rejected:

- **Bag-aware expected-final-score evaluator.** Best sign agreement of any
  candidate (86.2%) and by far the worst in play (9.0% vs 48.4%). Cause:
  capping each colour's claim by *current* frontier (~0–4 cells early) collapses
  its minimum back to banked VP, so the forecast never fires. Kept off by
  default. `eval::TUNED`.
- **Tuned leaf coefficients** (`tune`, coordinate descent). Fitted weights scored
  3.26 vs the incumbent's 3.88 on a held-out seed. The objective's noise floor
  was far above the effect size — the baseline swung 3.6 points between a 12- and
  40-game run of identical code.
- **Rollouts (`depth_cap` > 0).** 400 games × 2 seeds: a short rollout (4) loses
  by ~5 SE, a deep one (10) is a wash. Keep `depth_cap = 0`. The rollout policy
  is `prior_weights`, too crude to improve on the static evaluation.

**Methodological lesson, learned the hard way three times:** correlation with
outcomes is *not* the same as being usable by a search, and small samples
manufacture findings. `eval-fit` exists to check the first; the 95% Wilson
interval on `head-to-head` and ≥400 games exists for the second.

## 5. Performance

Profiled by instrumenting the search directly (`perf` needs
`perf_event_paranoid ≤ 1`; it is 4 and not writable, valgrind absent). **~5.6×
faster overall, 79 s → ~14 s** on a fixed 16-game 4p benchmark, results
byte-identical at every step.

Per simulation ~49–55 µs, of which **2.7 expansions × 14.4 µs `expand()` is
~80%**. Wins: hoisting `nearby_kingdom_count` out of per-move validation (~200
board-wide flood fills per expansion), precomputing leader kingdoms in
`prior_weights` (~1800 per expansion), `sort_by_cached_key`, keys precomputed
before the top-K sort, a membership mask replacing an O(n²) `contains`, and an
array replacing a per-expansion `HashMap`. One further attempt (mirroring child
repetition flags to avoid pointer-chasing in `select_child`) was **reverted** —
it measured as noise, so the cache-miss theory was wrong.

Remaining headroom: **2.7 expansions per simulation** is high for MCTS, which
should expand ~1 and reuse the tree. With rollouts rejected (§4), value comes
from a single static evaluation per leaf, so the tree's job is finding positions
where that evaluation is reliable. Whether deeper paths beat more samples is
genuinely open and needs its own A/B — not a guess.

## 6. Workstreams

### A. Search correctness & representation
- A1 ✅ Turn/round-aware horizon; never cut mid-turn.
- A2 ⬜ **Chance handling for tile draws.** Still open and untouched. The bag is
  drawn with `rng.below(total)`, a genuine chance node, and every search here
  treats it as deterministic. In a *shared* bag the opponent's draw competes for
  your colours — a real strategic blind spot, and a candidate explanation for
  why compute scales less than it should.
- A3 ✅ Tactical tests: 94 tests covering war, revolts, treasures, monuments,
  termination, legality, determinism.
- A4 ✅ `SearchReport`, CI intervals, budget manager.

### B. Evaluation  → the binding constraint
- B1 ⬜ Calibrated value from self-play. **Everything else is blocked behind
  this.** Evidence: compute scales only +24% for 15×; the rejected eval showed
  good correlation with no play strength; rollouts add nothing because there is
  nothing better to sample.
- B2 ✅ Rollouts — **tested and rejected** (§4). Do not revisit without new
  prior evidence.
- B3 ⬜ Feature set, as a *tuning* exercise over the existing form rather than a
  redesign: the 19 `LeafWeights` are extracted and tunable, but the objective is
  too noisy to fit at the current budget. Needs a cheaper or lower-variance
  objective first.

### C. Priors
- C1 ⬜ Shallow-lookahead priors. Implemented and opt-in; too slow at every node.
- C2 ✅ ε-floor and per-kind diversity in pruning.

### D. Learning (NN, GPU)
- D1–D4 ⬜ Untouched. Note this is the standard route to genuinely strong play in
  a game with this much hidden structure, and it is the most likely answer to
  "human level" — but B1 must be solved first, or the NN bootstraps from noise.

### E. Tuning & ladder automation
- E1 ✅ `arena4` (4p ladder), `head-to-head` with Wilson intervals, `eval-fit`.
- E2 ✅ `tune` built; objective currently too noisy to be useful (§4).
- E3 ⬜ Regression gate in CI. **Not done, and this is the highest-value small
  item** — nothing prevents a silent strength regression, and several nearly
  shipped this session.

## 7. Milestones (rewritten for 3–4p)

- **M1** ✅ Rules engine correct; agent plays 3–4p with no illegal moves and no
  degenerate games; beats Random ~10:1 on score.
- **M2** ⬜ Beat Random and a *4p* reference agent at a stated margin on ≥1000
  games per cell, on two seeds. (The old 2p Negamax rungs are unreachable —
  alpha-beta does not play this game.)
- **M3** ⬜ Eval calibration: a leaf value whose correlation with final margin
  translates into measurable playing strength.
- **M4** ⬜ NN agent beats the heuristic agent ≥60% head-to-head.
- **M5** ⬜ Push to plateau; strongest agent becomes the reference for map work.

## 8. Non-goals

- Map generation/evaluation (deferred to `004`, re-enabled after M5).
- Human-strength *claims* until a human benchmark exists. The goal is human
  strength; the current evidence is ladder-internal only.