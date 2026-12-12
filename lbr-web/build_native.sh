#!/bin/sh
# Build the native Django binding. Run from the repo root or this directory.
# Extra RUSTFLAGS from the caller are appended (musl needs -C target-feature=-crt-static).
set -e
cd "$(dirname "$0")"
RUSTFLAGS="-C target-cpu=generic ${RUSTFLAGS:-}" cargo build --release --features python
cp target/release/liblbr_rules.so ../../lbr_rules.so.new
mv ../../lbr_rules.so.new ../../lbr_rules.so
echo "Built LBR/lbr_rules.so"
