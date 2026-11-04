#!/usr/bin/env bash
# Streamlined iteration: gen + train only, no per-iter ladders.
# Per-iter ladders run after the chain to measure the best checkpoint.
set -euo pipefail

cd "$(dirname "$0")/.."

START_ITER=${1:-1}
END_ITER=${2:-3}
GAMES=${3:-2000}
SIMS=${4:-400}
DEPTH=${5:-8}
PY=${PY:-.venv/bin/python}
BIN=target/release/tigris-and-euphrates
# RUNS: output dir (keep each map's run separate). MAP: board for self-play.
RUNS=${RUNS:-runs}
MAP_ARG=""
[ -n "${MAP:-}" ] && MAP_ARG="--map $MAP"
mkdir -p "$RUNS"

cargo build --release

for ITER in $(seq "$START_ITER" "$END_ITER"); do
    case "$ITER" in
      0) ALPHA=0.0; INIT="" ;;
      1) ALPHA=0.35; INIT="$RUNS/w$((ITER-1)).bin" ;;
      *) ALPHA=0.7;  INIT="$RUNS/w$((ITER-1)).bin" ;;
    esac
    [ -n "$INIT" ] && [ ! -f "$INIT" ] && INIT=""
    NET_ARG=""
    [ -n "$INIT" ] && NET_ARG="--net $INIT"

    echo "=== iteration $ITER: alpha=$ALPHA games=$GAMES sims=$SIMS depth=$DEPTH init=${INIT:-none} ==="

    $BIN gen \
      --games "$GAMES" --sims "$SIMS" --depth "$DEPTH" --children 100 \
      --alpha "$ALPHA" --seed "$((100 + ITER))" $NET_ARG $MAP_ARG \
      --threads 8 --parallel 4 --record-stride 3 \
      --out "$RUNS/it$ITER.bin"

    # Train: keep the full mix of all iters so the value head sees a wide spread.
    $PY train/train.py \
      --replay "$RUNS/it$ITER.bin" $RUNS/it*.bin \
      --init "$INIT" \
      --out "$RUNS/w$ITER.bin" \
      --epochs 12 --batch 4096 --lr 2e-3

    cp "$RUNS/w$ITER.bin" "$RUNS/best.bin"
    echo "saved w$ITER.bin and best.bin"
done

echo "=== done: iters $START_ITER..$END_ITER ==="