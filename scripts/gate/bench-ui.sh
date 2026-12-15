#!/usr/bin/env bash
# Browser performance: the WASM checker against native time on the same
# histories, WASM and initial JavaScript sizes, the first rendered demo
# scenario under 4x CPU throttling, and timeline frame times. Writes
# evidence/ui/perf.json and regenerates the docs (docs/BENCHMARKS.md).
# Timings vary with host load; the load average is recorded per run.
set -euo pipefail
. "$(dirname "$0")/lib-bin.sh"
root="$(pwd)"
bin="$BIN"; [[ "$bin" = /* ]] || bin="$root/$bin"
web/scripts/build-wasm.sh
data=$(mktemp -d); trap 'rm -rf "$data"' EXIT
# Serial histories, seed 1, as `anomaly bench` writes them (--runs 0:
# write the files, measure nothing).
"$BIN" bench --runs 0 --families d --sizes 20000,100000 --data "$data" --out "$data/gen-d.json"
"$BIN" bench --runs 0 --families a --sizes 10000 --data "$data" --out "$data/gen-a.json"
mkdir -p evidence/ui
cd web
ANOMALY_PERF_BIN="$bin" \
ANOMALY_PERF_DATA="$data" \
ANOMALY_PERF_OUT="$root/evidence/ui/perf.json" \
ANOMALY_PERF_COMMAND="make bench-ui (scripts/gate/bench-ui.sh)" \
  scripts/pw-env.sh npx --no-install playwright test --config playwright.perf.config.ts
cd "$root"
node scripts/gen/all.ts
