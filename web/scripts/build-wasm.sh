#!/usr/bin/env bash
# Build the checker for the browser: cargo (wasm32), wasm-bindgen (web
# target) into web/src/wasm/ (git-ignored), wasm-opt -Oz, then print the
# raw, gzip and brotli sizes of the optimised module.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
out="$root/web/src/wasm"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

for tool in cargo wasm-bindgen wasm-opt node; do
  command -v "$tool" >/dev/null || { echo "build-wasm: $tool not found" >&2; exit 1; }
done

cd "$root"
cargo build -p anomaly-wasm --release --locked --target wasm32-unknown-unknown
target_dir="${CARGO_TARGET_DIR:-$root/target}"
wasm="$target_dir/wasm32-unknown-unknown/release/anomaly_wasm.wasm"

mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" "$wasm"
wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int \
  --enable-sign-ext --enable-mutable-globals --strip-debug \
  -o "$out/anomaly_wasm_bg.wasm" "$out/anomaly_wasm_bg.wasm"
node "$here/size.mjs" "$out/anomaly_wasm_bg.wasm"
