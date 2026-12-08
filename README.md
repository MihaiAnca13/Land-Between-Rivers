# Tigris & Euphrates

An unofficial, fan-made Rust engine, AI, and desktop game for Reiner Knizia's
*Tigris & Euphrates*.

![A four-player game in progress](docs/screenshot.png)

It plays 2–4 players, ships with a PUCT / AlphaZero-style agent, generates and
scores procedural boards, and includes a browser WebAssembly policy used by
[OnlineBoardGamers](https://github.com/DodgerB85/OnlineBoardGamers-Server).

## What is here

- **Rules engine** — `src/game.rs`, with the full 2/3/4-player turn and conflict rules.
- **Agents** — legacy PUCT (`src/puct.rs`) and the shipped maxⁿ AlphaZero-style search (`src/az.rs`, 243-feature model in `runs/best.bin`). The shipped model beats the hand-written evaluator by **+1.67 mean score per seat** at 400 sims (74% top finishes; 600 paired games).
- **Desktop game** — a macroquad UI you can play against the agent (`src/visualizer.rs`).
- **Training** — self-play generation and the PyTorch trainer in `train/`.
- **Maps** — the rulebook board, generated boards, and a MAP-Elites map search.
- **LBR policy** — a WebAssembly bridge for the OnlineBoardGamers browser AI.
- **Web bindings** — `lbr-web/`, a thin LBR JSON adapter with PyO3 and Wasm bindings; it contains no rules.

## Play

Linux needs the usual audio/input libraries for macroquad:

```sh
sudo apt install build-essential pkg-config libasound2-dev libudev-dev \
  libx11-dev libxi-dev libgl1-mesa-dev
```

macOS and Windows need only a stable Rust toolchain. Then:

```sh
git clone https://github.com/MihaiAnca13/Land-Between-Rivers
cd Land-Between-Rivers

cargo run --release --features game -- play
```

You are seat 2 by default (`--seat` is a zero-based index). Click to place
tiles and leaders. `C` places a catastrophe, `X` swaps tiles, `U` undoes,
`P` passes, `S` saves a screenshot, and `Q` quits.

Watch the agent play itself:

```sh
cargo run --release --features game -- selfplay
```

Choose a board:

```sh
cargo run --release -- maps
cargo run --release --features game -- play --map twin-bends
```

![A portfolio of generated boards](docs/maps/portfolio.png)

## Build and test

Build the Django and Wasm LBR bindings:

```sh
lbr-web/build_native.sh   # writes <OBG>/LBR/lbr_rules.so
lbr-web/build_wasm.sh     # writes <OBG>/LBR/static/LBR/engine/
```

```sh
cargo test --release
cargo test --release --features game
cargo run --release -- perft
```

The deterministic `perft` benchmark is the quickest way to check that a rules
change did not break move generation. The long AI-strength checks are ignored by
default; run `cargo test --release -- --ignored` to include them.

## Train

```sh
python3 -m venv .venv
.venv/bin/pip install -r train/requirements.txt
./train/iterate.sh 0 3000 300 8
```

See [`docs/neural-agent.md`](docs/neural-agent.md) for the full pipeline and
[`docs/TRAINING-REPORT.md`](docs/TRAINING-REPORT.md) for the current numbers.

## Documentation

- [`docs/README.md`](docs/README.md) — documentation index
- [`docs/prd/000-overview.md`](docs/prd/000-overview.md) — goals and acceptance criteria
- [`docs/prd/001-game-rules.md`](docs/prd/001-game-rules.md) — complete rules
- [`docs/neural-agent.md`](docs/neural-agent.md) — network and training pipeline
- [`docs/map-harness.md`](docs/map-harness.md) — map generation and evaluation
- [`docs/LBR.md`](docs/LBR.md) — browser WebAssembly policy for OnlineBoardGamers
- [`docs/dev/PLAN.md`](docs/dev/PLAN.md) and [`docs/dev/BUGS.md`](docs/dev/BUGS.md) — historical development notes

## License

MIT. The code and the AI-generated art in this repository are released under
the MIT license. See [`LICENSE`](LICENSE) and
[`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md) for third-party notices.

## Disclaimer

This is an unofficial fan project. It is not affiliated with, endorsed by, or
sponsored by Reiner Knizia or the publishers of *Tigris & Euphrates*. The game
name and rules belong to their respective owners.

The art assets in this repository were generated with AI. The implementation was
inspired by [0b01/tigris-and-euphrates](https://github.com/0b01/tigris-and-euphrates/tree/main).
