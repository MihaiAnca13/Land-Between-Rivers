# Map harness — how balance is measured

Phase X of [`PLAN.md`](dev/PLAN.md). 4 players only; hidden hands on.

## The problem with the old harness

`eval-maps` used to:

- pass one agent config, so "rotate agents through seats" was a no-op;
- drive the legacy PUCT agent (no net, no hidden-hand handling) rather than the
  shipped `az` agent;
- report "first-player advantage" as `seat 0 win rate`, although seat 0 is not
  necessarily the starter;
- compute three quality inputs that carried no signal (`opening_diversity` was
  ~1.0 by construction, `scoring_diversity` was near-constant, `interaction`
  saturated at 3 conflicts per game).

## What it does now

### Seat blocks (common random numbers)

Games are played in blocks of four. Each block uses **one tile-bag seed** and
forces the starter to each seat once:

```
block b, offset o  ->  same bag, starter o, agents rotated by o
```

The only difference between the four games is who starts. That is what makes a
turn-order effect visible instead of drowning in tile-draw noise.

### Turn-order fairness, not seat fairness

A winner is assigned to `(winner_seat − start_seat) mod 4`. Index 0 is the
starter. Fairness is computed on those four rates, with Wilson 95% intervals.
`starter_advantage = P(order 0 wins) − 0.25`.

Absolute seat rates are still reported, but only as a diagnostic: with random
starters they measure nothing.

### Sample sizes

At 4p the expected rate is 0.25 and the per-cell standard error is
`sqrt(0.1875/n)`:

| games | 95% half-width | resolves |
|---|---|---|
| 40 | ±13.4pp | nothing |
| 290 | ±5.0pp | 5pp biases |
| 1150 | ±2.5pp | 2.5pp biases |
| 7000 | ±1.0pp | 1pp biases |

The gate rejects a map only when a turn-order cell's Wilson interval is disjoint
from `0.25 ± margin` (default 8pp), or when fairness changes across search
budgets by more than 0.15.

### Metrics that pay for their games

| metric | what it catches |
|---|---|
| `win_rate_by_order` + CI | turn-order advantage |
| `avg_margin_by_order` | score advantage even when wins are even |
| `score_spread` | blowouts |
| `lead_change_rate`, `comeback_rate` | one-player runaway / no drama |
| `conflict_rate`, `monument_rate` | interaction and building |
| `opening_entropy_bits`, `distinct_openings` | map opening variety |
| `strategy_entropy` | distinct winning shapes (bottleneck colour × treasures) |
| `cap_rate`, `avg_moves` | degenerate or stalled games |

### Controls

Never call a map unbalanced without a control. `--include-controls` appends:

1. a mirror-symmetric generated map,
2. a deliberately lopsided map (`maps::lopsided_map`),
3. the rulebook map.

If the order bias appears on the symmetric map too, the cause is turn order or
the engine, not the map.

## Static sieve

`search-maps` runs MAP-Elites over a small behaviour grid
(temple count × river density × temple clustering). Fitness is `MapGeometry::score`,
computed from the spec alone — no games. Publications: one map per behaviour cell,
ranked. Feed the elites to `eval-maps` for the expensive part.

Locked generator rules: width 13–16 and height 8–11, no mirroring (seat balance
is checked by quadrant spread instead), 6–14 temples at minimum Manhattan
distance 4, every usable land component contains a temple, at least
`4 × players` opening leader slots, every temple has ≥ 2 free neighbours, 1–3
rivers that enter and leave the board, and exactly one 2×2 pond inline in the
course.

## Reproduce

```sh
cargo run --release -- search-maps --iters 20000 --seed 1 --top 12 --out elites.json
cargo run --release -- eval-maps --maps 0 --include-controls \
  --games 480 --sims 100 --net runs/best.bin --seed 42 --out control.json
cargo run --release -- eval-maps --maps-file elites.json \
  --games 480 --sims 100 --net runs/best.bin --out portfolio.json
```

Reports are JSON: per-map geometry, metrics, and every game record, so a claim
can be re-derived from `(seed, stage, games, sims, net)`.
