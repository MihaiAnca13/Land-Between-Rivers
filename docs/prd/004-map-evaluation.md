# 004 — Procedural Map Generation & Self-Play Evaluation

Status: `DEFERRED` — do **not** implement until the agent reaches M4/M5 in
[`../PRD-AI-STRENGTH.md`](../PRD-AI-STRENGTH.md). The current generator/tests
exist but map *selection* is meaningless with a weak agent.

This is the final section of the PRD and the capstone of the AI work.

## 1. Map representation

- E1: A `MapSpec` captures the playable layout:
  - `width`, `height`,
  - `river: Bitboard` (river cells),
  - `start_temples: Bitboard` (the `t` cells that seed treasures),
  - optional `land_mask` constraints.
- E2: The default `MapSpec` reproduces the rulebook board exactly (so existing
  tests and perft results are unchanged).
- E3: `MapSpec::to_board()` builds a `Board`; `TnEGame::with_map(spec, players,
  seed)` starts a game on it.

## 2. Generation

- E4: `generate_maps(count, seed) -> Vec<MapSpec>` procedurally produces
  candidate maps by varying terrain, temples, treasures, and river layouts.
- E5: **Playability constraints** enforced before a map is admitted:
  - river and land are disjoint; every river cell is blue-placeable;
  - at least `K_start` starting temples (default 10) placed on land, not river;
  - board is 8-connected-connected enough that every temple is reachable along
    non-catastrophe cells;
  - no treasure/temple outside bounds;
  - symmetric-enough spawn opportunities: at least `num_players` distinct temple
    neighbourhoods free for leader placement at start.
- E6: Rejected maps are regenerated (bounded retries); generator is seeded and
  deterministic.

### Locked generator parameters

- Size: width ∈ [13,16], height ∈ [8,11] (bitboard stride stays 16).
- **Water = rivers, not lakes.** A river MUST be a thin, connected waterway
  (cells of degree ≤ 2, no wide 2-D blobs), spanning/branching like a
  watercourse — *except* the one guaranteed water square below.
- **Water-monument guarantee (kept):** exactly one 2×2 all-water square that
  touches land, so a blue/water monument is buildable. This is the single
  allowed "pond"; it may be carved into a river bend.
- **River count:** 2–4 rivers; length scaled `[(w+h)/2, (w+h)]` (to be revisited
  once the river algorithm is chosen).
- **Temple spacing:** minimum pairwise **Manhattan distance 4**. If a small map
  cannot fit the scaled count at distance 4, reduce the count (never the
  spacing) and record a warning.
- Temples: scaled with area, 6 (smallest) → 14 (largest).
- Opening leader slots ≥ `num_players`.

## 3. Self-play harness

- E7: `run_selfplay(map, players, agents, seed, games)` plays complete games
  where each seat is driven by a configured PUCT agent.
- E8: Agents rotate through all seats across games to control turn-order bias.
- E9: Random seeds vary per game to account for tile draws.
- E10: Collect per-game records: seat, winner, final scores, treasures,
  conflicts, game length, opening strategy signature, scoring-source histogram.

## 4. Metrics

### 4.1 Fairness
- Win rate by seat (target ≈ `1/players` each).
- Final-score distribution by seat.
- First-player advantage = seat-0 win rate − expected.

### 4.2 Strategic diversity
- Variety of successful opening strategies.
- Diversity of scoring sources and kingdom development.
- Whether multiple approaches can win.

### 4.3 Gameplay quality
- Average game length.
- Frequency and outcomes of conflicts.
- Interaction/competition for territory.
- Frequency of runaway (one-sided) victories.

## 5. Scoring & ranking

- E11: Combine fairness + quality metrics into a `MapScore` with documented
  weights; reject maps with significant seat advantages (chi-square / Wilson
  bounds) and undesirable gameplay patterns; rank the remainder.
- E12: Statistical confidence for fairness metrics (Wilson interval for
  proportions; bootstrap CI for score means).

## 6. Progressive evaluation

- E13: Screening 40–100 games/map → Evaluation 200–500 → Validation 1000+.
- E14: Final validation uses **fresh seeds** never used in earlier stages.

## 7. Validation against AI weaknesses

- E15: Finalists re-evaluated with agents of differing strength/strategy
  (different search budgets, evaluator weightings, mixed agents).
- E16: A map must not pass merely because all agents share one weakness;
  require cross-budget consistency (ranking stable within a tolerance).

## 8. Outputs

- E17: `eval-maps` writes JSON: ranked maps, per-map balance & quality scores,
  confidence estimates, and a human-readable gameplay-statistics block.
- E18: Reproducibility: `(generator seed, map id, game seed base, player count,
  sims)` fully determines the report.

## 9. CLI

```
cargo run --release -- eval-maps \
  --maps 20 --games 100 --players 4 --seed 42 \
  --stage screening --sims 200 --out maps.json
```

---

## Evaluating Procedurally Generated Maps Using AI Self-Play

Goal:
Generate Tigris & Euphrates maps and use 4-player AI self-play to
identify maps that are balanced and produce interesting gameplay.

Pipeline:

1. Generate candidate maps
   - Procedurally generate maps with different terrain, temples,
     treasures, and river layouts.
   - Enforce basic constraints to ensure maps are playable.

2. Run 4-player AI self-play
   - Use PUCT-based agents to play complete games.
   - Run hundreds or thousands of games per candidate map.
   - Rotate agents through all four seats to control for turn-order bias.
   - Vary random seeds to account for tile draws and other randomness.

3. Collect evaluation metrics

   Fairness:
   - Win rate by player seat (ideally ~25% each).
   - Final score distributions by seat.
   - First-player advantage.

   Strategic diversity:
   - Variety of successful opening strategies.
   - Diversity of scoring sources and kingdom development.
   - Whether multiple approaches can lead to victory.

   Gameplay quality:
   - Average game length.
   - Frequency and outcomes of conflicts.
   - Player interaction and competition for territory.
   - Frequency of runaway victories or one-sided games.

4. Score and rank maps
   - Combine fairness and gameplay-quality metrics.
   - Reject maps with significant seat advantages.
   - Reject maps with undesirable gameplay patterns.
   - Rank remaining maps according to predefined criteria.

5. Progressive evaluation
   - Screening: 40–100 games per map to eliminate obvious problems.
   - Evaluation: 200–500 games for promising candidates.
   - Validation: 1,000+ games for finalists.
   - Use fresh random seeds for final validation.

6. Validate against AI weaknesses
   - Evaluate finalists using agents with different strategies.
   - Compare results across different PUCT search budgets.
   - Test mixed-agent games to expose exploitable map features.
   - Avoid selecting maps that only appear balanced because all
     agents share the same weaknesses.

Expected output:
   - A ranked collection of candidate maps.
   - Balance and gameplay-quality scores for each map.
   - Statistical confidence estimates for fairness metrics.
   - Detailed gameplay statistics explaining each map's ranking.

Main challenge:
An AI might fail to discover a powerful strategy that makes a map
unbalanced. Therefore, equal win rates between identical agents do
not prove that a map is balanced. Validation with stronger and
strategically diverse agents is essential.
