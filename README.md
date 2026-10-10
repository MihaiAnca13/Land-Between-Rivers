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

# Procedural-map evaluation pipeline (rank maps by balance/quality)
cargo run --release -- eval-maps \
  --maps 20 --games 100 --players 4 --seed 42 \
  --stage screening --sims 200 --out maps.json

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
- `src/puct.rs` — multiplayer PUCT (priors, completed-round rollouts, max-n backup).
- `src/maps.rs` — `MapSpec`, procedural generation + playability constraints.
- `src/arena.rs` — self-play harness, metrics, ranking, progressive evaluation.
- `minimax-local/` — vendored search library (negamax, MCTS, interfaces).

## Notes

- The engine is deterministic given `(map, num_players, seed)`.
- `MapSpec::default_map()` reproduces the rulebook board exactly, so `perft`
  and legacy behaviour are unchanged.
- The legacy 2-player `Negamax` path is preserved; `Puct` is the multiplayer
  agent used by the evaluation pipeline.
