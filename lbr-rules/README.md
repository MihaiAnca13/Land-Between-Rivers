# LBR rules engine

The rules crate for Land Between Rivers. Django loads it as a native Python
module and the browser loads the same crate as WebAssembly. It is a member of
this repository, alongside the LBR game engine and AI policy.

## Build

From this directory:

```sh
./build_native.sh   # writes <OBG>/LBR/lbr_rules.so for Django
./build_wasm.sh     # writes <OBG>/LBR/static/LBR/engine/
```

The engine repository sets `-C target-cpu=native` for its own AI builds. The
scripts override that: the native module targets a generic CPU and the Wasm
build uses SIMD. Do not build this crate for Wasm without the script's
`RUSTFLAGS`, or wasm-bindgen will reject the native-target wasm.

The Docker image runs the native build. The Wasm files are committed static
assets, so a deploy does not need the Rust toolchain for the browser build.
Rebuild both after changing the crate. Bump `RULES_VERSION` when rule behavior
changes; Django rejects a browser running an older version.

## Test

```sh
cargo test
```

The tests cover the rulebook cases, draws, replay and the per-seat projection.
The OnlineBoardGamers front-end runs the Wasm export through the same facade
the game uses.

## State

The server owns the private position: every hand, the bag contents and order
(`bagOrder`) and the seed. Requests get a projection of it:

- the viewer's own hand (all hands for a practice game);
- the AI hands only when the request may run the AI;
- no private scores or held treasures before the game ends;
- no bag contents or `bagOrder`; only `bagCount`;
- no recorded draws.

The server applies each submitted action batch to the private position and
records the previous position for rewind.

Live hands live in that private position rather than `GamePlayer.moveDataJSON`,
so the board, hands, bag, draw record and rewind point save atomically. No
request or page receives another seat's hand unless it may run that seat's AI.
