#!/usr/bin/env bash
# Soak: one long run against a dedicated local PostgreSQL cluster with
# faults, then a check of the whole history. A consistent verdict at the
# level run is expected; any anomaly at that level is a finding to
# investigate (checker false positive or engine bug).
# Usage: scripts/soak.sh [MINUTES] [LEVEL] [WORKLOAD]
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
. tools/oracles/env.sh
minutes=${1:-120}; level=${2:-ser}; workload=${3:-a}
cargo build --release --locked -q -p anomaly-cli
bin="${CARGO_TARGET_DIR:-target}/release/anomaly"
base="$PWD/.local-data/soak"
mkdir -p "$base"
export ANOMALY_PG_DATA="$base/pg" ANOMALY_PG_SOCK="$base/sock" ANOMALY_PG_PORT=54339
export XDG_STATE_HOME="$base/state"
stop() { [ -d "$ANOMALY_PG_DATA" ] && "$ANOMALY_PG_BIN/pg_ctl" -D "$ANOMALY_PG_DATA" stop -m fast >/dev/null 2>&1 || true; }
trap stop EXIT
"$bin" init --target postgres
start=$(date +%s)
"$bin" run --target postgres --workload "$workload" --level "$level" --seed 7 \
  --duration "${minutes}m" --faults terminate,reset,delay,timeout
echo "soak: ${minutes} min requested, $(( $(date +%s) - start )) s wall, level $level, workload $workload"
