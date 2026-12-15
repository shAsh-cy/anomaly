#!/usr/bin/env bash
# Compare wasm-opt -O3 and -Oz on the checker's WASM module: raw, gzip and
# brotli size, and warm check time in Node's V8 (the engine Chromium uses)
# on the same histories as `make bench-ui`. Writes JSON to the path given
# (default evidence/ui/wasm-opt.json). The result backs ADR 0028.
# Usage: web/scripts/wasm-opt-compare.sh [out.json]
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
out="${1:-$root/evidence/ui/wasm-opt.json}"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
cd "$root"
. tools/oracles/env.sh
for tool in cargo wasm-bindgen wasm-opt node; do
  command -v "$tool" >/dev/null || { echo "wasm-opt-compare: $tool not found" >&2; exit 1; }
done
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

cargo build -p anomaly-wasm --release --locked --target wasm32-unknown-unknown
target_dir="${CARGO_TARGET_DIR:-$root/target}"
wasm-bindgen --target web --no-typescript --out-dir "$work/bindgen" \
  "$target_dir/wasm32-unknown-unknown/release/anomaly_wasm.wasm"
for level in O3 Oz; do
  mkdir -p "$work/$level"
  cp "$work/bindgen/anomaly_wasm.js" "$work/$level/"
  wasm-opt "-$level" --enable-bulk-memory --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-mutable-globals --strip-debug \
    -o "$work/$level/anomaly_wasm_bg.wasm" "$work/bindgen/anomaly_wasm_bg.wasm"
done

# The histories `make bench-ui` measures: serial, seed 1.
cargo build --release --locked -q -p anomaly-cli
bin="$target_dir/release/anomaly"
"$bin" bench --runs 0 --families a --sizes 10000 --data "$work/h" --out "$work/gen-a.json"
"$bin" bench --runs 0 --families d --sizes 100000 --data "$work/h" --out "$work/gen-d.json"

node "$here/wasm-opt-compare.mjs" "$out" "$(wasm-opt --version)" \
  "$work/O3" "$work/Oz" \
  evidence/planted/histories/P4-si-b-seed0.jsonl "$work/h/a-10000.jsonl" "$work/h/d-100000.jsonl"
