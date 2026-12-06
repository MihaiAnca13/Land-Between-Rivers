# 000 — Overview

## 1. Problem

`tigris-and-euphrates` currently implements a 2-player T&E engine with a
negamax agent. The rulebook supports **2 to 4 players**, and the strategic value
of a position is fundamentally **multiplayer**: the winner is whoever has the
highest weakest-colour score, so a leading player is a shared target.

We need:

1. A complete, tested rules engine for 2, 3, and 4 players.
2. A search agent that plays all counts reasonably well:
   - **PUCT** (Predictor + Upper Confidence bounds applied to Trees),
   - **heuristic priors** over actions (probability floor retained),
   - a **domain-specific leaf evaluator**,
   - **multiplayer-aware value backup** (per-player utility vectors).
3. A **procedural map generator** and a **self-play evaluation pipeline** that
   ranks maps by balance and gameplay quality (detail in [004](004-map-evaluation.md)).

## 2. Goals

- G1: A single binary/CLI that can `play`, `selfplay`, `solve`, and (later)
  `eval-maps` for 2/3/4 players.
- G2: Rules parity with the rulebook and FAQ for every listed action.
- G3: An agent that climbs a fixed strength ladder as high as compute allows
  (see [`../PRD-AI-STRENGTH.md`](../PRD-AI-STRENGTH.md)).
- G4: Reproducible evaluation: fixed seeds + fixed simulation budgets give
  bit-identical game logs.

## 3. Sequencing (2026 revision)

AI strength is the primary workstream. Map generation/evaluation (`004`) is
**deferred** until the agent is competitive.

1. Agent strength (PRD-AI-STRENGTH, phases A–E).
2. Then map generation/evaluation (`004`).

## 3. Non-goals

- Neural network priors/value heads (heuristics only for now).
- Networked multiplayer or a server.
- Perfect information solvers for the full game (state space is too large).

## 4. Glossary

| Term | Meaning |
|------|---------|
| Dynasty | A player's colour-agnostic faction: 4 leaders (red priest, blue farmer, green trader, black king). |
| Leader | A wooden disk placed adjacent to a temple; enables scoring/wars. |
| Kingdom | An orthogonally connected group containing ≥1 leader plus any tiles. |
| Treasure | Wild cube; fills the player's lowest colour at scoring. |
| Monument | 2×2 facedown tiles + marker; awards its two colours when matching leaders are in the kingdom. |
| Revolt (internal conflict) | Same-colour leader placed into an occupied kingdom; fought over red temples. |
| War (external conflict) | Joining two kingdoms that each hold a same-colour leader; fought over that colour's tiles. |
| PUCT | Tree search selecting `argmax_a Q(s,a) + c·P(s,a)·√ΣN / (1+N(s,a))`. |
| Backup | Propagating a value vector from a leaf to the root (negamax for 2p; max-n / regret for 3–4p). |

## 5. Acceptance criteria (summary)

- AC-1: `cargo test --release` passes, including all pre-existing tests. ✅
- AC-2: `cargo run --release -- perft` still runs. ✅
- AC-3: `cargo run --release -- selfplay --players 4 --games N --seed S`
  completes N deterministic games and prints per-seat win rates. ✅
- AC-4: `cargo run --release -- eval-maps ...` runs. ⏸ **deferred** with `004`.
- AC-5: **Replaced.** The old "PUCT wins ≥55% vs legacy Negamax" criterion is
  now tracked as the strength ladder in
  [`../PRD-AI-STRENGTH.md`](../PRD-AI-STRENGTH.md) (milestones M1–M5). Current
  status: **M0** (beats Random, loses to Negamax d1).
