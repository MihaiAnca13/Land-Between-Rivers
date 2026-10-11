#!/usr/bin/env bash
# Run a comprehensive 4p ladder: trained agent vs hand-written heuristic baseline.
# Use after the iterate_chain.sh to measure the final strength.
set -euo pipefail

cd "$(dirname "$0")/.."

NET=${1:-runs/best.bin}
GAMES=${3:-200}
SIMS=${4:-400}
ALPHA=${5:-1.0}
DEPTH=${6:-8}
BIN=target/release/tigris-and-euphrates

cargo build --release

echo "=== 4p ladder: candidate ($NET, sims=$SIMS, alpha=$ALPHA) vs heuristic (sims=$SIMS) ==="
SEATS="heur:${SIMS}:0:${DEPTH}:100,heur:${SIMS}:0:${DEPTH}:100,az:${SIMS}:${ALPHA}:${DEPTH}:100,az:${SIMS}:${ALPHA}:${DEPTH}:100"
$BIN nnladder --games "$GAMES" --seed 21 --net "$NET" --seats "$SEATS" || true

echo
echo "=== self-play quality of the candidate (4 agents, same net) ==="
SEATS="az:${SIMS}:${ALPHA}:${DEPTH}:100,az:${SIMS}:${ALPHA}:${DEPTH}:100,az:${SIMS}:${ALPHA}:${DEPTH}:100,az:${SIMS}:${ALPHA}:${DEPTH}:100"
$BIN nnladder --games "$GAMES" --seed 33 --net "$NET" --seats "$SEATS" || true