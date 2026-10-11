#!/usr/bin/env bash
# Long training run: self-play (league) -> TD(lambda) train -> ladder, looping.
#
#   ./train/loop.sh [first_iter] [iterations] [games] [sims] [depth]
#
# Design notes, because several choices here are not arbitrary:
#
#  * The **ladder is the only gate**. Loss curves, self-play scores and the
#    search value all move for reasons unrelated to strength; this pipeline has
#    already produced one checkpoint that looked better on every proxy and
#    played worse.
#
#  * The ladder reference is a **fixed** agent (the hand-written evaluator at
#    400 sims), and the candidate is evaluated at alpha=1 regardless of the
#    alpha that generated its data. So the curve is comparable across
#    iterations and measures the network, not the mixture.
#
#  * **alpha adapts.** The current network is weaker than the evaluator, so
#    generating at alpha=1 would feed the trainer worse games than the
#    bootstrap. alpha rises only while the ladder is improving and falls back
#    on a regression.
#
#  * **lambda is 1.0 while alpha is 0.** At alpha=0 the "search value" is the
#    hand-written evaluator, and bootstrapping on it trains the network to
#    imitate the very thing it is meant to overtake. lambda starts contributing
#    only once the search is network-backed.
#
#  * **The pool is a league**: self-play, the hand-written evaluator, and the
#    last few checkpoints, to fight non-transitivity and coverage collapse.
set -euo pipefail
cd "$(dirname "$0")/.."

# The progress table is parsed by a script, not read by a human, and this box's
# locale renders decimals as "0,105" — which makes `printf %.3f` fail outright
# and would silently poison every logged number.
export LC_ALL=C
export LANG=C

ITER0=${1:-0}
ITERS=${2:-20}
GAMES=${3:-4000}
SIMS=${4:-300}
DEPTH=${5:-8}
ALPHA0=${ALPHA0:-0.5}
# Wall-clock budget. The loop stops between iterations once it is exceeded, so a
# long unattended run cannot overshoot by more than a single iteration.
HOURS=${HOURS:-5.5}
ALPHA_STEP=${ALPHA_STEP:-0.15}
LAM=${LAM:-0.9}
PY=${PY:-/tmp/opencode/tnevenv/bin/python}
BIN=target/release/tigris-and-euphrates
RUNS=runs
LOG=$RUNS/progress.csv
PLATEAU_PATIENCE=${PLATEAU_PATIENCE:-4}
MIN_GAIN=${MIN_GAIN:-0.03}

cargo build --release >/dev/null

mkdir -p "$RUNS"
if [ ! -f "$LOG" ]; then
  echo "iter,alpha,lam,games,records,gen_s,ep_s,pol,value,win,score,cand_vs_ref,self_play,note" > "$LOG"
fi

alpha=$ALPHA0
best=-1e9
stale=0

pool_spec() {
  # self (the learner's own net at the current alpha) + the evaluator +
  # up to the three most recent checkpoints.
  local p="self,heur"
  local n=0
  for f in $(ls -t "$RUNS"/w*.bin 2>/dev/null | head -3); do
    p="$p,$f"
    n=$((n + 1))
  done
  echo "$p"
}

DEADLINE=$(( $(date +%s) + $(printf '%.0f' "$(echo "$HOURS * 3600" | bc -l)") ))

for ((k = ITER0; k < ITER0 + ITERS; k++)); do
  if [ "$(date +%s)" -ge "$DEADLINE" ]; then
    echo "time budget of ${HOURS}h reached; stopping."
    break
  fi
  # These hold a flag *and* its value, so they are expanded unquoted: with
  # quotes the whole thing becomes one argument and the trainer receives
  # `--init "--init ..."`.
  NET=""
  INIT=""
  if [ -f "$RUNS/best.bin" ]; then
    NET="--net $RUNS/best.bin"
    INIT="--init $RUNS/best.bin"
  fi

  # lambda only bites once the search is network-backed; see the header.
  if [ -z "$NET" ]; then L=$LAM; else L=$LAM; fi
  if [ "$alpha" = "0" ] || [ -z "$NET" ]; then L=1.0; fi

  POOL=$(pool_spec)
  echo "=== iter $k  alpha=$alpha lambda=$L games=$GAMES pool=[$POOL] ==="

  t0=$(date +%s)
  GENOUT=$($BIN gen --games "$GAMES" --sims "$SIMS" --depth "$DEPTH" --children 100 \
    --alpha "$alpha" --learner-seats 2 --pool "$POOL" \
    --seed $((1000 + k)) $NET --out "$RUNS/it$k.bin" 2>&1)
  echo "$GENOUT" | grep -E "^  games=" 
  t1=$(date +%s)

  # Warm start from the incumbent; the trainer keeps the best-val checkpoint.
  # The glob already contains it$k.bin; passing it twice would duplicate the
  # newest games, which biases the mix toward the current policy.
  TRAIN_OUT=$($PY train/train.py --replay $RUNS/it*.bin \
    $INIT --out "$RUNS/w$k.bin" \
    --epochs 12 --batch 4096 --lr 2e-3 --lam "$L" 2>&1)
  echo "$TRAIN_OUT" | grep -E "value target|^epoch 12" | tail -2
  t2=$(date +%s)

  read -r POL VALUE WIN SCORE <<<"$(echo "$TRAIN_OUT" | grep '^epoch 12' | sed 's/.*pol=\([0-9.]*\).*v=\([0-9.]*\) w=\([0-9.]*\) s=\([0-9.]*\).*/\1 \2 \3 \4/')"
  POL=${POL:-0}; VALUE=${VALUE:-0}; WIN=${WIN:-0}; SCORE=${SCORE:-0}

  # Ladder: candidate at alpha=1 in seats 0 and 2, fixed reference in 1 and 3.
  LAD=$($BIN nnladder --games 200 --seed 21 --net "$RUNS/w$k.bin" --alpha 1 \
    --seats "az:400:1:$DEPTH:100,heur:400:0:8:100,az:400:1:$DEPTH:100,heur:400:0:8:100" 2>/dev/null)
  echo "$LAD" | grep -E "^  [0-9]"
  CAND=$($PY - "$LAD" <<'EOF'
import re, sys
# Rows are ranked by score, so the seat index is the only reliable identity.
vals = []
for l in sys.argv[1].splitlines():
    m = re.search(r"seat (\d+).*score=\s*([0-9.]+)", l)
    if m and int(m.group(1)) in (0, 2):
        vals.append(float(m.group(2)))
print(sum(vals) / len(vals) if vals else 0.0)
EOF
)

  # Self-play quality: the candidate against itself, all four seats.
  SELF=$($BIN nnladder --games 100 --seed 33 --net "$RUNS/w$k.bin" --alpha 1 \
    --seats "az:400:1:$DEPTH:100,az:400:1:$DEPTH:100,az:400:1:$DEPTH:100,az:400:1:$DEPTH:100" 2>/dev/null \
    | grep -oE "score=\s*[0-9.]+" | grep -oE "[0-9.]+" | awk '{s+=$1;n++} END{if(n)printf "%.3f",s/n}')

  gain=$($PY -c "print(f'{$CAND - $best:+.4f}')")
  note=""
  if $PY -c "exit(0 if $CAND > $best + $MIN_GAIN else 1)"; then
    best=$CAND
    stale=0
    if $PY -c "exit(0 if $alpha < 1.0 else 1)"; then
      alpha=$($PY -c "print(min(1.0, round($alpha + $ALPHA_STEP, 2)))")
      note="alpha+"
    fi
    cp "$RUNS/w$k.bin" "$RUNS/best.bin"
    note="${note}promoted"
  else
    stale=$((stale + 1))
    if $PY -c "exit(0 if $alpha > 0.05 else 1)"; then
      alpha=$($PY -c "print(max(0.0, round($alpha - $ALPHA_STEP, 2)))")
      note="alpha-"
    fi
    note="${note}stale$stale"
  fi

  RECS=$(echo "$GENOUT" | grep -oE "records=[0-9]+" | head -1 | cut -d= -f2)
  echo "$k,$alpha,$L,$GAMES,$RECS,$((t1-t0)),$((t2-t1)),$POL,$VALUE,$WIN,$SCORE,$CAND,$SELF,$note" >> "$LOG"
  printf 'iter %d: candidate-vs-ref %.3f (best %.3f, gain %s) self_play %s  [%s]\n' \
    "$k" "$CAND" "$best" "$gain" "$SELF" "$note"

  if [ "$stale" -ge "$PLATEAU_PATIENCE" ]; then
    echo
    echo "PLATEAU: no gain > $MIN_GAIN for $stale iterations (best candidate mean $best)."
    echo "Stopping. Progress in $LOG; best checkpoint in $RUNS/best.bin."
    exit 0
  fi
done

echo
echo "finished $ITERS iterations. best candidate mean $best at $RUNS/best.bin"
echo "progress: $LOG"
