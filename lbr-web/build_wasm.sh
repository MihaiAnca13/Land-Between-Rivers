#!/bin/sh
# Build every browser asset into the OBG static folders:
# the rules engine (LBR/static/LBR/engine) and the AI policy + default net (LBR/static/LBR/ai).
set -e
cd "$(dirname "$0")"
# Byte-identical output needs identical paths: OBG builds the committed copies
# in Docker (tools/build_lbr_engine.sh), not with this script on a host.
export RUSTFLAGS="-C target-feature=+simd128 -C strip=symbols"
wasm-pack build --target web --release --no-opt --no-pack -d out --features wasm
mkdir -p ../../static/LBR/engine
cp out/lbr_rules.js ../../static/LBR/engine/lbr_rules.mjs
cp out/lbr_rules_bg.wasm ../../static/LBR/engine/lbr_rules_bg.wasm
rm -rf out
cd ..
wasm-pack build --target web --release --no-opt --no-pack -d lbr-web/policy-out --features wasm
mkdir -p ../static/LBR/ai
cp lbr-web/policy-out/tne.js ../static/LBR/ai/lbr_policy.mjs
cp lbr-web/policy-out/tne_bg.wasm ../static/LBR/ai/lbr_policy_bg.wasm
cp runs/best.bin ../static/LBR/ai/best.bin
rm -rf lbr-web/policy-out
echo "Built LBR/static/LBR/engine/ and LBR/static/LBR/ai/"
