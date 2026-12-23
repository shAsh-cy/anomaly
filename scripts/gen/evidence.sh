#!/usr/bin/env bash
# Regenerate every committed evidence file and everything derived from it.
# Needs a local PostgreSQL (tools/oracles/env.sh) and adya on PATH; Elle
# runs only when ANOMALY_ELLE_JAR points at an elle-cli jar.
# Usage: scripts/gen/evidence.sh [all|enumeration|planted|differential|c2|local|bench|scenarios]
# Timings vary with host load; every other field is deterministic.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
. tools/oracles/env.sh
. scripts/lib/pg.sh
export PATH="$HOME/.cargo/bin:$PATH"
# Stop the clusters this script starts (ADR 0014), also on failure.
pg_track
trap pg_stop_started EXIT
cargo build --release --locked -q -p anomaly-cli
B="${CARGO_TARGET_DIR:-target}/release/anomaly"
export XDG_STATE_HOME="${XDG_STATE_HOME:-$PWD/.local-data/state}"
what=${1:-all}
run() { [ "$what" = all ] || [ "$what" = "$1" ]; }

if run enumeration; then
  mkdir -p evidence/enumeration
  for p in tiny deletes small wide; do
    "$B" enumerate --preset "$p" --json > "evidence/enumeration/$p.json"
  done
  "$B" enumerate --random 1000000 --json > evidence/enumeration/random.json
fi
if run planted; then
  "$B" plant --seeds 20 --budget 200 --out evidence/planted
fi
if run local; then
  "$B" experiment local --seeds 3 --duration 20s --max-txns 300 --out evidence/local
fi
if run c2; then
  "$B" experiment c2 --seeds 20 --profile random,skew --duration 30s --max-txns 100 --processes 4 --skew-processes 12 --out evidence/c2
fi
if run differential; then
  # The PostgreSQL inputs are committed files; regenerate them only on
  # purpose with `anomaly run --target postgres --workload d ...`.
  "$B" differential --count 500 --min-ops 10 --max-ops 1000 --jobs 3 --elle-skip refdb-ru --elle-timeout 300 --elle-heap 1g --elle-cycle-search-ms 1000 --elle-crosscheck 10 \
    --out evidence/differential --name results.json evidence/differential/pg/*.jsonl
  "$B" elle-reference --timeout 20 --out evidence/oracles/elle-reference.json
fi
if run bench; then
  "$B" bench --sizes 1000,10000,100000 --runs 5 --data bench/data --out evidence/bench/bench.json --adya-timeout 900
  "$B" bench --sizes 1000000 --runs 5 --families d --data bench/data --out evidence/bench/bench-1m.json --adya-timeout 900
fi
if run scenarios; then
  pg=$(ls evidence/c2/histories/pg-rr-*.jsonl | head -1)
  "$B" scenarios --out web/public/data/scenarios --pg "$pg"
fi
node scripts/gen/all.ts
