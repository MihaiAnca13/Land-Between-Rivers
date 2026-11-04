#!/usr/bin/env bash
# Train one net per map, in sequence, then gate each against the heuristic on
# its own board.
#
#   ./train/all_maps.sh [maps...]     (default: twin-bends long-bend the-fork)
#
# Output per map: runs/<map>/{it*,w*,best}.bin, runs/<map>/gate.txt.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ $# -gt 0 ]; then MAPS=("$@"); else MAPS=(twin-bends long-bend the-fork); fi
BIN=target/release/tigris-and-euphrates

for MAP in "${MAPS[@]}"; do
  echo "##### $MAP  $(date '+%F %T')"
  RUNS="runs/$MAP" MAP="$MAP" ./train/iterate_chain.sh 0 3 2000 400 8
  $BIN nnladder --games 150 --seed 21 --map "$MAP" --net "runs/$MAP/best.bin" \
    --seats az:400:0.7:8:100,heur:400:0:8:100 2>&1 | tail -1 | tee "runs/$MAP/gate.txt"
done
echo "##### all maps done  $(date '+%F %T')"
