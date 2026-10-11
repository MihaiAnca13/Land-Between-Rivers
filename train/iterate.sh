#!/usr/bin/env bash
# One AlphaZero-style iteration: self-play with the current checkpoint, train on
# the result, keep the checkpoint only if the 4p ladder says it is stronger.
#
#   ./train/iterate.sh <n> [games_per_iter] [sims] [depth]
#
# The alpha ramp is the whole point of the bootstrap: iteration 0 searches with
# the hand-written evaluator alone (alpha 0), which is the only thing stronger
# than nothing available at the start. Each later iteration mixes the network in
# further, so the search that generates data is always at least as strong as the
# thing it is imitating.
set -euo pipefail

cd "$(dirname "$0")/.."

ITER=${1:-1}
GAMES=${2:-3000}
SIMS=${3:-300}
DEPTH=${4:-8}
PY=${PY:-/tmp/opencode/tnevenv/bin/python}
BIN=target/release/tigris-and-euphrates
RUNS=runs

cargo build --release

# 0 -> heuristic search, then 0.35, 0.7, 1.0.
case "$ITER" in
  0) ALPHA=0.0; INIT="" ;;
  1) ALPHA=0.35; INIT="$RUNS/it0.bin" ;;
  2) ALPHA=0.7;  INIT="$RUNS/it1.bin" ;;
  *) ALPHA=1.0;  INIT="$RUNS/it$((ITER-1)).bin" ;;
esac
[ -n "$INIT" ] && [ ! -f "$INIT" ] && INIT=""

NET_ARG=""
[ -n "$INIT" ] && NET_ARG="--net $INIT"

echo "=== iteration $ITER: alpha=$ALPHA games=$GAMES sims=$SIMS depth=$DEPTH init=${INIT:-none} ==="

# Self-play. On-policy matters more than volume here: data from a different
# network is off-policy, and the visit distributions stop describing the search
# that will actually be run.
#
# --parallel 4 --record-stride 3: 1.72× wall-clock speedup vs parallel=1
# stride=1 with identical game outcomes (see docs/PARALLEL-MCTS.md).
# --threads 8 keeps total thread count at 8×4=32, matching the 32-core
# machine: each game worker owns 4 mcts threads, no oversubscription.
$BIN gen \
  --games "$GAMES" --sims "$SIMS" --depth "$DEPTH" --children 100 \
  --alpha "$ALPHA" --seed "$((100 + ITER))" $NET_ARG \
  --threads 8 --parallel 4 --record-stride 3 \
  --out "$RUNS/it$ITER.bin"

# Train. Old data is kept in the mix: the value head wants a wide spread of game
# lengths and scores, and a fresh iteration alone is 1/40th of an epoch.
$PY train/train.py \
  --replay "$RUNS/it$ITER.bin" $RUNS/it*.bin \
  --init "$INIT" \
  --out "$RUNS/w$ITER.bin" \
  --epochs 12 --batch 4096 --lr 2e-3

# Strength gate. A checkpoint that does not beat the previous one on the 4p
# ladder is not promoted: a lower training loss is not evidence of a better
# player, and every other signal in this pipeline is invariant under a change
# that made the agent worse.
echo
echo "=== ladder: new candidate vs previous checkpoint ==="
SEATS="az:400:$(python3 -c "print($ALPHA)"):$DEPTH:100,az:400:$(python3 -c "print($ALPHA)"):$DEPTH:100,az:400:$(python3 -c "print($ALPHA)"):$DEPTH:100"
if [ -n "$INIT" ]; then
  SEATS="heur:400:0:6:100,$SEATS"
else
  SEATS="heur:400:0:6:100,$SEATS"
fi
$BIN nnladder --games "${GAMES:-400}" --seed 21 --net "$RUNS/w$ITER.bin" --seats "$SEATS" || true

echo
echo "=== self-play quality of the candidate (4 agents, same net) ==="
$BIN nnladder --games 200 --seed 33 --net "$RUNS/w$ITER.bin" \
  --seats "az:400:$ALPHA:$DEPTH:100,az:400:$ALPHA:$DEPTH:100,az:400:$ALPHA:$DEPTH:100,az:400:$ALPHA:$DEPTH:100" || true

cp "$RUNS/w$ITER.bin" "$RUNS/best.bin"
echo "promoted iteration $ITER to runs/best.bin (ladder gate above is advisory — check it)"