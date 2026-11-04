# Tigris and Euphrates

Rust engine + AI for Reiner Knizia's *Tigris & Euphrates*, supporting **2, 3 and
4 players**, a **PUCT** agent with heuristic priors and multiplayer-aware value
backup, and a **procedural-map self-play evaluation** pipeline.

- [rulebook](https://images.zmangames.com/filer_public/92/3f/923f8aba-72f1-4aa5-9622-d648ad1a9aa7/kn25_rulebook_web.pdf)

## Product requirements

The full specification lives in [`docs/prd/`](docs/prd/):

| Doc | Topic |
|-----|-------|
| [000](docs/prd/000-overview.md) | Overview, goals, acceptance criteria |
| [001](docs/prd/001-game-rules.md) | Complete rules (all player counts) |
| [002](docs/prd/002-multiplayer.md) | 2/3/4-player adaptation |
| [003](docs/prd/003-ai-search.md) | PUCT, priors, evaluator, backup |
| [004](docs/prd/004-map-evaluation.md) | Map generation + self-play evaluation |

Implementation tracking: [`docs/PLAN.md`](docs/PLAN.md). **Current focus:** agent
strength ([`docs/PRD-AI-STRENGTH.md`](docs/PRD-AI-STRENGTH.md)); map generation
is deferred until the agent is competitive.

## Commands

```sh
# Deterministic move-generation benchmark
cargo run --release -- perft

# 2-player negamax self-play (prints every move + score)
cargo run --release -- test

# Headless N-player PUCT self-play
cargo run --release -- selfplay --players 4 --games 20 --sims 100 --seed 42
cargo run --release -- selfplay --players 3 --games 10 --random-maps

# Strength ladder: PUCT vs a Negamax opponent (seat-rotated, Elo)
cargo run --release -- head-to-head --games 28 --sims 400 --depth 1 --opponent negamax

# 4p ladder, current agent vs an incumbent, paired seats
cargo run --release -- nnladder --games 300 --seed 21 \
  --seats "az:1600:0:8:100,heur:400:0:8:100,az:1600:0:8:100,heur:400:0:8:100"

# Neural agent: self-play data -> train -> ladder (docs/neural-agent.md)
./train/iterate.sh 0 3000 300 8
cargo run --release -- gen --games 3000 --sims 300 --depth 8 --alpha 0 --out runs/it0.bin
/tmp/opencode/tnevenv/bin/python train/train.py --replay runs/it0.bin --out runs/w0.bin

# Play against it (4p, you are seat 1, ~4000 sims/move)
cargo run --release --features game -- play --players 4 --seat 1 --sims 4000

# Choose a board: the rulebook map or a generated one that passed the gate
cargo run --release -- maps
cargo run --release --features game -- play --map twin-bends
cargo run --release --features game -- play --map the-fork --finish-round

# Desktop game (macroquad window)
cargo run --release --features game -- play
cargo run --release --features game -- selfplay   # watch AI self-play
```

### `eval-maps` and `search-maps`

`eval-maps` measures **turn-order fairness**, not absolute seat win rates: games
are played in blocks of `players`, one tile-bag seed per block, with every
starter forced once (`--single-start` disables this). The measuring agent is the
shipped `az` agent with hidden hands on; `--show-hands`, `--seats`, `--net`,
`--determinizations`, `--budgets` and `--finish-round` override it.

```sh
# Static sieve: MAP-Elites over geometry, no games played (seconds)
cargo run --release -- search-maps --iters 20000 --seed 1 --top 12 --show --out elites.json

# Controls: rulebook map, a symmetric generated map, a lopsided map
cargo run --release -- eval-maps --maps 0 --include-controls \
  --games 480 --sims 100 --net runs/best.bin --seed 42 --out control.json

# Evaluate a MAP-Elites portfolio
cargo run --release -- eval-maps --maps-file elites.json --games 480 --sims 100 \
  --net runs/best.bin --out portfolio.json
```

Stages only change the default game count: `screening` (40), `evaluation` (200),
`validation` (1000). At 4p, ~290 games/seat is the minimum that resolves a 5pp
turn-order bias with a 95% Wilson interval; the gate uses a ±8pp equivalence
band by default (`--gate-margin`).

## Architecture

- `src/game.rs` — rules engine, bitboards, seeded RNG, N-player turn/conflict logic.
- `src/solver.rs` — legacy 2-player `minimax::Game` impl, move generation, evaluator.
- `src/eval.rs` — factorized action view, domain evaluator (utility vector), priors.
- `src/puct.rs` — legacy multiplayer PUCT (kept as the strength yardstick).
- `src/az.rs` — MCTS-maxⁿ: the shipped agent. NN priors/values blended with the
  hand evaluator, subtree retained between plies, maxⁿ backup.
- `src/features.rs` + `src/nn.rs` — 243-feature state encoding and the MLP.
- `src/gen.rs` + `src/replay.rs` — 32-core self-play and the replay format.
- `train/` — PyTorch trainer and the iteration driver.
- `src/maps.rs` — `MapSpec`, procedural generation, locked playability
  constraints, static `MapGeometry` score, and the built-in boards
  (`default`, `twin-bends`, `long-bend`, `the-fork`).
- `src/mapsearch.rs` — MAP-Elites over map geometry (portfolio, no games).
- `src/arena.rs` — self-play harness, order-based fairness metrics, ranking.
- `minimax-local/` — vendored search library (negamax, MCTS, interfaces).

Current best agent and the evidence for it: [`docs/neural-agent.md`](docs/neural-agent.md).

## Notes

- The engine is deterministic given `(map, num_players, seed)`.
- `MapSpec::default_map()` reproduces the rulebook board exactly, so `perft`
  and legacy behaviour are unchanged.
- Two searches are kept: `puct` (the original yardstick) and `az` (the shipped
  agent). `nnladder` puts them on the same boards so the comparison is exact.
