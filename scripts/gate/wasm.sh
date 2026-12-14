#!/usr/bin/env bash
# Gate stage: WASM build of the checker (wasm-bindgen, wasm-opt, sizes).
set -euo pipefail
cd "$(dirname "$0")/../.."
web/scripts/build-wasm.sh
