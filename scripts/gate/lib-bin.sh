# Sourced by gate stages: build the release CLI once and set BIN.
cd "$(git rev-parse --show-toplevel)"
. tools/oracles/env.sh
cargo build --release --locked -q -p anomaly-cli
BIN="${CARGO_TARGET_DIR:-target}/release/anomaly"
