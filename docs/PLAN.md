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

Ladder yardstick: Random → Negamax d1 → d2 → d4 → previous agent.

### A. Search correctness & representation  → M1
- [ ] A1 Turn/round-aware horizon (honor `same_player_continues`).
- [ ] A2 Chance handling for tile draws (determinization / chance nodes).
- [ ] A3 Tactical unit tests (forced wins/conflicts, no-blunder, legality, determinism).
- [ ] A4 Transposition table (collision-checked), node reuse, time/budget manager.

### B. Evaluation  → M2
- [ ] B1 Calibrated value (expected final min-score margin / win prob).
- [ ] B2 Prior-driven rollouts to terminal, blended with static value.
- [ ] B3 Feature set (kingdoms, temples, treasures, monuments, conflict, bag).

### C. Priors  → M2
- [ ] C1 Shallow-lookahead priors (1–2-ply); keep ε-floor + per-kind diversity.

### D. Learning (NN, GPU)  → M3
- [ ] D1 Self-play data pipeline.
- [ ] D2 Policy+value NN (Rust burn/candle, or Python trainer + Rust inference).
- [ ] D3 Supervised bootstrap → AlphaZero-lite self-play training.
- [ ] D4 Integrate net into PUCT (CPU inference; GPU training).

### E. Ladder & tuning  → M4/M5
- [ ] E1 Automated round-robin/Elo with significance.
- [ ] E2 Weight/hyperparameter tuning.
- [ ] E3 Regression gate vs previous checkpoint.

### Milestones
- [ ] M1 beat Random & Negamax d1 ≥75%.
- [ ] M2 beat d2 ≥75%, d4 ≥55% (heuristic-only).
- [ ] M3 NN agent beats M2 agent ≥60%.
- [ ] M4 NN agent beats d4 ≥80% (2/3/4p).
- [ ] M5 push Elo to plateau; agent becomes reference for map work.

## Phase E — Map generation & evaluation  (PRD 004)  ⏸ DEFERRED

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
