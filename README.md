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

# Desktop game (macroquad window)
cargo run --release --features game -- play
cargo run --release --features game -- selfplay   # watch AI self-play
```

### `eval-maps` stages

Progressive budgets (PRD 004 §5): `screening` (40), `evaluation` (200),
`validation` (1000). Override with `--games`. `validation` mixes agent budgets
and a regret-weighted agent to guard against shared AI weaknesses.

## Architecture

- `src/game.rs` — rules engine, bitboards, seeded RNG, N-player turn/conflict logic.
- `src/solver.rs` — legacy 2-player `minimax::Game` impl, move generation, evaluator.
- `src/eval.rs` — factorized action view, domain evaluator (utility vector), priors.
- `src/puct.rs` — legacy multiplayer PUCT (kept as the strength yardstick).
- `src/az.rs` — MCTS-maxⁿ: the shipped agent. NN priors/values blended with the
  hand evaluator, subtree retained between plies, maxⁿ backup.
- `src/features.rs` + `src/nn.rs` — 193-feature state encoding and the MLP.
- `src/gen.rs` + `src/replay.rs` — 32-core self-play and the replay format.
- `train/` — PyTorch trainer and the iteration driver.
- `src/maps.rs` — `MapSpec`, procedural generation + playability constraints.
- `src/arena.rs` — self-play harness, metrics, ranking, progressive evaluation.
- `minimax-local/` — vendored search library (negamax, MCTS, interfaces).

Current best agent and the evidence for it: [`docs/neural-agent.md`](docs/neural-agent.md).

## Notes

- The engine is deterministic given `(map, num_players, seed)`.
- `MapSpec::default_map()` reproduces the rulebook board exactly, so `perft`
  and legacy behaviour are unchanged.
- Two searches are kept: `puct` (the original yardstick) and `az` (the shipped
  agent). `nnladder` puts them on the same boards so the comparison is exact.
