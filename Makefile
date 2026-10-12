default:
	cargo run --release --features game -- selfplay
play:
	cargo run --release --features game -- play
flame:
	cargo flamegraph --root -- test && open flamegraph.svg
perft:
	cargo run --release -- perft
test:
	cargo test --release
