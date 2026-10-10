# PRD — AI Strength (primary workstream)

Status: `ACTIVE`. Supersedes the strength ambitions in `003-ai-search.md`
(kept as the *v0 heuristic-PUCT* design). Map evaluation (`004`) is **deferred**
until this is done.

## 1. Objective

Build the **strongest practical Tigris & Euphrates agent** we can, measured on a
fixed ladder, and only then return to map generation/evaluation. "Done" is not a
single number — it is a **monotonically improving, measurable ladder** that we
push as high as compute allows.

- Players: 2, 3, 4 (agent must work for all).
- Determinism: fixed seeds + fixed budget ⇒ identical play.
- Legality: never plays an illegal move; never degenerates (no infinite loops).

## 2. Current status (baseline v0)

Heuristic PUCT (`src/puct.rs` + `src/eval.rs`), after recent fixes:

| Matchup | Result |
|---|---|
| PUCT(sims 200, depth 6) vs Random | ~15–5 (wins) |
| PUCT(sims 200, depth 6) vs Negamax depth 1 | **loses ~0–12** |
| Rulebook map, 4p self-play seat fairness | uniform (χ²≈1.1) |

Root causes already fixed: binary/zero value signal (now graded), lossy Zobrist
hash, top-K pruning that excluded whole action kinds. **Remaining: it is simply
weak** — it loses to a 1-ply baseline.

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
- A1 **Turn/round-aware horizon**: search whole turns/rounds; never cut mid-turn
  (honor `same_player_continues`). Primary suspect for the Negamax-d1 losses.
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
- C1 Replace hand weights with **shallow-lookahead priors** (1–2-ply negamax-style
  score over children), which strictly dominates the current guesses.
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

- **M1**: beats Random and **Negamax d1** ≥ 75%; no degenerate games.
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
