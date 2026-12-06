# OnlineBoardGamers (LBR) policy

[OnlineBoardGamers](https://github.com/DodgerB85/OnlineBoardGamers-Server) runs
the LBR game in the browser. Its AI seats load a WebAssembly version of this
engine, search four hidden-hand deals, and submit one legal action per turn.

The bridge is in `src/lbr.rs` and `src/lbr_wasm.rs`. The native `lbr-move` and
`lbr-serve` commands remain available for debugging:

```sh
cargo run --release -- lbr-move --sims 400 --alpha 0.7 < request.json
cargo run --release -- lbr-serve --sims 400 --alpha 0.7
```

## Build the browser policy

From this directory:

```sh
RUSTFLAGS="-C target-feature=+simd128" wasm-pack build \
  --target web --out-dir /tmp/lbr-policy-wasm --release --no-opt --features wasm
```

Copy `tne.js` to the LBR checkout as `LBR/static/LBR/ai/tne.mjs`, and copy
`tne_bg.wasm` next to it. The per-map weights (`best.bin`, `twin-bends.bin`,
`long-bend.bin`, `the-fork.bin`) live in the same directory.

## API

The generated module exposes `LbrPolicy`:

- `plan(request, seed, sims, alpha)` — returns one action or a list of deals.
- `search_deal(request, seed, dealSeed, sims, alpha)` — searches one deal.
- `combine(request, seed, results, perDealSims)` — merges deal results.

`request` is `{"state": <LBR state>, "seat": <seat>}`. The JS rules step and
action validation stay in the OnlineBoardGamers repository.
