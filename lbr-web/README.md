# lbr-web

Thin Land Between Rivers adapter over the donor engine (`TnEGame`).

This crate contains **no game rules**. It owns:

- the client-facing LBR JSON position and its per-viewer projection;
- translation between LBR actions and donor actions;
- the Django PyO3 module and the browser Wasm module.

Every position is rebuilt into `tne::game::TnEGame` before an action is applied.
The donor engine remains the single rules implementation.

## Build

```sh
./build_native.sh   # writes <OBG>/LBR/lbr_rules.so for Django
./build_wasm.sh     # writes <OBG>/LBR/static/LBR/engine/ and the AI policy + default net to <OBG>/LBR/static/LBR/ai/
```

The engine repository's `.cargo/config.toml` sets `-C target-cpu=native`. The
scripts override it: generic CPU for the Django module, SIMD for Wasm.

## Test

```sh
cargo test
```

The rulebook tests live in the donor engine (`cd .. && cargo test --lib`).
