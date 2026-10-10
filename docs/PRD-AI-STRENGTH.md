# PRD — AI Strength (primary workstream)

Status: `ACTIVE`. Supersedes the strength ambitions in `003-ai-search.md`
(kept as the *v0 heuristic-PUCT* design). Map evaluation (`004`) is **deferred**
until this is done.

> **Read [`BUGS.md`](BUGS.md) first.** It holds rules-engine defects that
> silently change final scores and game length — including a unification tile
> awarding a victory point the rulebook explicitly forbids, the green trader
> taking one treasure where the rule says "all but one", and 163 tiles in play
> instead of 153. An agent tuned against an incorrect rules engine learns the
> wrong game, and no amount of search or evaluation work makes up for it. That
> register is worked before this one.

## 1. Objective

Build the **strongest practical Tigris & Euphrates agent** we can, measured on a
fixed ladder, and only then return to map generation/evaluation. "Done" is not a
single number — it is a **monotonically improving, measurable ladder** that we
push as high as compute allows.

- Players: 2, 3, 4 (agent must work for all).
- Determinism: fixed seeds + fixed budget ⇒ identical play.
- Legality: never plays an illegal move; never degenerates (no infinite loops).

## 2. Current status

Heuristic PUCT (`src/puct.rs` + `src/eval.rs`), after the 2026-10 value-signal
and turn-horizon fixes:

| Matchup | Result |
|---|---|
| PUCT(sims 400, depth 6, 100 children) vs Random | 12–0 (wins) |
| PUCT(sims 400, depth 6, 100 children) vs Negamax depth 1 | ~~16–11–1 over 28 games (57%)~~ — **retracted**, see below |
| Rulebook map, 4p self-play seat fairness | uniform (χ²≈1.1); all games terminate |

**The 57% figure above is retracted** (review 2026-10-10, see `PLAN.md`). It
rests on 28 games, where the 95% interval is roughly ±17 points — the result is
not distinguishable from a coin flip, and every ladder claim in this document
inherited that weakness. `head-to-head` now reports a Wilson interval and a
significance flag, and the 2p ladder has since been re-measured at 400 games:
the alpha-beta engine at depth 3 sits at **48.4% [43.5–53.3]** against Negamax
depth 2 — a wash, so the 2p ladder has not actually advanced.

**Player count is 3–4, not 2** (rulebook: "A game for 3 to 4 players"). Two
points follow, and both were missed until this review:
- Alpha-beta cannot be the 4p agent. It negates on every seat change, which
  assumes zero-sum; with 3–4 players each seat maximises its own score, so the
  negation inverts the wrong objective. `EngineEvaluator` was likewise a
  hardcoded `P1 − P2`. **The 4p agent is PUCT**; alpha-beta is retained only as
  a 2p yardstick.
- There was **no 4p measurement tooling** — `head_to_head_agent` hardcoded
  `start_game(2, …)`. Added `arena4`, scoring mean final score / win rate / mean
  rank, which is the only well-defined notion of "winning" in a 4p race.

**Root cause found and fixed (the real reason it lost to a 1-ply baseline):**
the two-player utility was still *binary*. The squash divided the centred value
by the mean absolute deviation, and for two players `(raw_i − mean)/mad ≡ ±0.5`,
so every non-tied leaf collapsed to the same two values (≈0.12/0.88). The
search had no gradient and picked moves essentially at random. Replaced with a
**fixed-scale squash** (`DomainEvaluator::utility_vector`, scale = 100). This
alone moved PUCT vs Negamax d1 from **0–12 → ~57%**.

Earlier fixes (kept): lossy Zobrist hash, top-K pruning that excluded whole
action kinds. **Remaining: a 200–400-sim PUCT is still only about as strong as
1-ply negamax** — it needs effective priors (C1) and a calibrated value (B) to
beat the deeper baselines.

## 3. Baseline ladder (the yardstick)

Every claim of strength is a win-rate + Elo over these opponents, seats rotated,
seeds fixed, ≥N games with significance:

1. Random
2. Legacy `Negamax<Evaluator>` depth 1
3. Legacy `Negamax<Evaluator>` depth 2
4. Legacy `Negamax<Evaluator>` depth 4
5. Previous best agent (regression gate: new version must beat last)

Later rungs (self-play / human-proxy):
6. Current agent vs a frozen earlier checkpoint of itself
7. Mixed-agent pools (different budgets/evaluators) to avoid shared blind spots

## 4. Workstreams (priority order)

### A. Search correctness & representation  → M1
- A1 ✅ **Turn/round-aware horizon**: search whole turns/rounds; never cut mid-turn
  (honor `same_player_continues`). Done in `puct.rs` (tree search + rollouts).
- A2 **Chance handling for tile draws**: replace single cloned-RNG sampling with
  determinization (sample K worlds, average) or explicit chance nodes.
- A3 **Tactical unit tests**: forced conflicts/wins, no-blunder positions, illegal
  moves, determinism.
- A4 **Infra**: real transposition table (Zobrist, collision-checked), node reuse,
  time/budget manager, clean `SearchReport`.

### B. Evaluation  → M2
- B1 **Calibrated value**: estimate expected final min-score margin / win
  probability from self-play data (regression on features), not raw `get_eval`.
- B2 **Rollouts**: prior-driven rollouts to terminal (or long horizon) blended
  with the static value ("roll through completed rounds").
- B3 **Feature set**: kingdom size/colours, leader adjacency to temples, treasure
  reach, monument control, conflict readiness (incl. hand support), bag scarcity,
  turn-order context.

### C. Priors  → M2
- C1 **Shallow-lookahead priors** (1–2-ply negamax-style score over children),
  which strictly dominates the hand weights. Implemented
  (`DomainEvaluator::shallow_prior_weights`, `PuctConfig.shallow_depth`) but
  full-board lookahead is too slow at every node — must be depth-limited
  (root-first) and re-tuned.
- C2 Keep the ε-floor; keep per-kind diversity in pruning.

### D. Learning (NN)  → M3
- D1 **Self-play data pipeline**: generate games from the best agent, store
  (state features, policy, outcome).
- D2 **Network**: small policy+value NN (e.g. residual MLP or CNN over the
  16×11 board planes) in Rust (`burn`/`candle`) or a Python trainer exporting
  weights for a Rust inference path.
- D3 **Training**: supervised bootstrap on heuristic-guided self-play, then
  AlphaZero-lite (PUCT with NN priors/value, self-play targets).
- D4 **Inference**: integrate net into PUCT; keep CPU path; use GPU for training.

### E. Tuning & ladder automation  → M3/M4
- E1 Automated ladder/round-robin with Elo + confidence.
- E2 Weight/hyperparameter tuning (coordinate descent / CMA-ES) for the
  heuristic version; NN hyperparams for the learned version.
- E3 Regression gate in CI-style script (agent must not regress vs previous).

## 5. Milestones (waypoints; the bar is "as high as we can")

- **M1**: beats Random ✅ (12–0) and **Negamax d1** — currently **57%** (16–11–1,
  28 games), not yet ≥ 75%; no degenerate games ✅.
- **M2**: beats **Negamax d2** ≥ 75% and **d4** ≥ 55% (heuristic-only).
- **M3**: NN-augmented agent beats the M2 agent ≥ 60% head-to-head.
- **M4**: NN agent beats **Negamax d4** ≥ 80%; stable across 2/3/4p.
- **M5**: push Elo to plateau; strongest agent becomes the reference for map
  evaluation.

Final acceptance: the highest ladder rung achieved, with reproducible Elo and
per-opponent win rates recorded in-repo; the agent must not regress vs the
previous checkpoint.

## 6. Decisions (locked)

- Rivers **with** the water-monument guarantee (map gen, later).
- Strength bar: **maximize** (no fixed ceiling).
- Neural networks **allowed**.
- **GPU available** for training.

## 7. Non-goals (for now)

- Map generation/evaluation (deferred to `004`, re-enabled after M4/M5).
- Human-strength guarantees (no human benchmark exists here); we optimize the
  ladder and Elo.
