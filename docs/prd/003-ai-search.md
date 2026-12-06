# 003 — AI Search: PUCT, Priors, Evaluator, Multiplayer Backup

Status: `BASELINE v0`. This document specifies the heuristic PUCT **as built**.
The forward plan for reaching a strong agent lives in
[`../PRD-AI-STRENGTH.md`](../PRD-AI-STRENGTH.md); treat this file as the design
of the current baseline, not the target.

## 1. Objectives

- A1: A **PUCT** agent that plays reasonably well for 2/3/4 players.
- A2: **Heuristic priors** guide exploration; a **probability floor** guarantees
  the search can still discover moves the priors underestimate.
- A3: A **domain-specific leaf evaluator** that captures T&E strategy.
- A4: **Multiplayer-aware value backup** using per-player utility vectors.
- A5: Deterministic **fixed-simulation** mode and a shared simulation budget.

## 2. Action representation (factorized)

- A6: Actions are decomposed into a factor tuple so priors can be learned/hand-
  tuned per factor and the branching factor is reduced:
  `(kind, position, tile_or_leader_colour, magnitude)`.
  `kind ∈ {PlaceTile, PlaceLeader, WithdrawLeader, PlaceCatastrophe,
  TakeTreasure, BuildMonument, DeclineMonument, WarSelectLeader, AddSupport,
  ReplaceTile, Pass}`.
- A7: Move generation yields a `FactorizedAction { kind, pos: Option<Pos>,
  colour: Option<Colour>, magnitude: u8 }`; a lossless `to/Action` conversion
  and a `from(Action)` exist. Search operates on the factorized form; the engine
  consumes `Action`.
- A8: Deterministic tie-break/order for generation so prior evaluation is
  reproducible.

## 3. Heuristic priors

- A9: `PriorFn(state, factorized_action) -> f32` returns an unnormalised weight.
  Requirements:
  - Placing leaders where they can generate points (near temples in a colour we
    lack).
  - Expanding kingdoms that improve the player's **weakest** scoring colour.
  - Building or securing monuments (own leader on monument colours in kingdom).
  - Connecting kingdoms to capture treasures (green leader reach).
  - Initiating **favourable** conflicts (positive local material/point swing).
  - Disrupting an opponent's valuable monument (via war/catastrophe).
- A10: Priors are normalised to a distribution over children:
  `P(a) = (1-ε)·softmax_or_ratio(w) + ε·(1/|children|)`.
  **Probability floor `ε` (default 0.05)** MUST be > 0.
- A11: Terminal/winning actions get prior boosted; clearly illegal ones are
  never generated.
- A12: For 3–4 players, priors are from the **perspective of the acting player**
  (utility is a vector, see §5).

## 4. Search: PUCT

- A13: Node stores `N(s)`, `N(s,a)`, `W(s,a)` as a **utility vector** per active
  player, and `P(s,a)`.
- A14: Selection:
  `a* = argmax_a  Q(s,a)[actor] + c_puct · P(s,a) · sqrt(N(s)) / (1 + N(s,a))`
  where `Q(s,a)[actor]` is the acting player's backed-up mean utility and
  `c_puct` default 1.5.
- A15: Expansion: on first visit, evaluate leaf with the **domain evaluator**
  to (a) produce the utility vector, and (b) produce priors for children.
- A16: Rollout policy (optional, budget-dependent):
  - `Roll through completed rounds` — play a whole round (all seats once) using
    priors before returning; avoids mid-round seat bias.
  - Fixed-length truncated rollout otherwise.
- A17: `Horizon cap reporting`: each search records the rollouts' depth limit
  and whether the cap was hit, surfaced in `SearchReport { sims, depth_cap,
  cap_hits, elapsed }`.

## 5. Multiplayer-aware value backup

- A18: Utility is a vector `u ∈ [0,1]^P` (P = active players): `u_i` estimates
  the (sigmoid-normalised) final score of player i from the leaf.
- A19: Leaf evaluator returns `u` for the leaf state via
  `DomainEvaluator::utility_vector(state) -> [f32; 4]`.
- A20: Backup modes:
  - 2 players → negamax backup (`u_actor`, `1-u_actor`), preserving legacy
    behaviour.
  - 3–4 players → **max-n backup**: propagate the utility vector unchanged up
    the tree (each node's value is the acting player's component). Optionally
    **regret-based** mixing with weight λ (default 0) toward
    `u_i / Σ_j u_j` to reduce kingmaking.
- A21: Terminal nodes assign `u_i = 1` to the winner, `0` to losers, and split
  ties evenly.

## 5b. Repetition handling (added)

- A-R1: A tree-level penalty applies to a child that returns to an ancestor
  state (`zobrist_hash`), so cyclic lines lose value during search.
- A-R2: Game-history avoidance: when choosing the real move, the agent skips
  root actions whose resulting state hash was already seen this game (bounded
  history), falling back to the most-visited action if all repeat.
- Deliberately *not* using hard action masking (shared blind spots would
  corrupt map-balance validation) nor a no-progress game-end rule; repetition
  handling improves play and lets games end naturally as the bag depletes.

## 6. Domain-specific leaf evaluator

- A22: `DomainEvaluator` blends, per player:
  - finalised `calculate_score()` (min colour after treasures) — dominant term,
  - colour balance penalty (max−min spread),
  - leader presence and adjacency to temples,
  - kingdom size and matching-tile counts,
  - treasure access (green leader + treasures in kingdom; special-border first),
  - monument control (matching leaders in monument kingdom),
  - conflict readiness (same-colour support tiles in hand; red for revolts),
  - bag scarcity for the player's weakest colour,
  - catastrophe availability,
  - endgame weighting when bag is nearly empty.
- A23: Output normalised to `[0,1]^P` via a monotone squash (e.g. logistic on
  the difference from the field mean). Must be **personality-free**: same
  weights for all seats (per-seat weights MAY be supplied for validation in
  [004](004-map-evaluation.md)).

## 7. Budgets & determinism

- A24: **Shared simulation budget**: one budget counter per search; every
  expansion/rollout decrements it. Default configurable
  `budget = sims` (fixed-simulation mode).
- A25: **Deterministic fixed-simulation mode**: PUCT with fixed `sims`, a seeded
  RNG, deterministic tie-breaks (by factorized index) yields identical chosen
  moves across runs.
- A26: Optional time budget (`--time-ms`) that stops search early; results are
  still reported with actual `sims` used.
- A27: `SearchReport` is emitted per move (JSON-serialisable) for the eval
  pipeline: `{ sims, depth_cap, cap_hits, elapsed_ms, root_value:[f32;4] }`.

## 8. Evaluation of strength

- A28: A `head_to_head` CLI runs PUCT vs legacy `Negamax<Evaluator>` with seat
  rotation and seeds; reports win rate + Elo delta.
- A29: Acceptance AC-5 in [000](000-overview.md).

## 9. Open questions

- AQ1: λ for regret mixing — tune via [004] validation.
- AQ2: Whether to add a small transposition table keyed by `zobrist_hash`.
