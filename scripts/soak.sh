#!/usr/bin/env bash
# Soak: long local runs in three segments, each checked whole by
# `anomaly run` at the end:
#   1. PostgreSQL REPEATABLE READ with faults (terminate, reset, delay, timeout)
#   2. PostgreSQL SERIALIZABLE with the same faults
#   3. Turso engine with MVCC (snapshot isolation), in-process, no faults
# Each segment records the peak resident memory of the run (which includes
# the check), the history size and the size of runs/. The retention cap
# (2 GB per run, 2 GB and 20 runs in runs/) bounds disk use. A consistent
# verdict at the level run is expected; any anomaly at that level is a
# finding to investigate. Each run is registered with scripts/lib/procs.sh
# and stopped, with the PostgreSQL cluster, when the script exits or is
# interrupted.
# Usage: scripts/soak.sh [MINUTES_PER_SEGMENT] [WORKLOAD]   (default 40, d)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
. tools/oracles/env.sh
minutes=${1:-40}; workload=${2:-d}
cargo build --release --locked -q -p anomaly-cli
bin="$PWD/${CARGO_TARGET_DIR:-target}/release/anomaly"
base="$PWD/.local-data/soak"
mkdir -p "$base"
export ANOMALY_PG_DATA="$base/pg" ANOMALY_PG_SOCK="$base/sock"
export XDG_STATE_HOME="$base/state"
. scripts/lib/procs.sh
procs_init soak
# Stop the run in progress (procs.sh), then the soak's cluster.
stop() {
  procs_cleanup || true
  [ -d "$ANOMALY_PG_DATA" ] && "$ANOMALY_PG_BIN/pg_ctl" -D "$ANOMALY_PG_DATA" stop -m fast >/dev/null 2>&1 || true
}
trap stop EXIT
trap 'stop; exit 130' INT
trap 'stop; exit 143' TERM

segment() {
  local target=$1 level=$2 faults=$3 log out status
  log=$(mktemp)
  echo "soak: segment $target $level, $minutes min, workload $workload, faults ${faults:-none}"
  "$bin" init --target "$target"
  local args=(run --target "$target" --workload "$workload" --level "$level" --seed 7
    --duration "${minutes}m")
  [ -n "$faults" ] && args+=(--faults "$faults")
  status=0
  procs_spawn /usr/bin/time -f "soak: peak rss %M KB, wall %e s" -o "$log" "$bin" "${args[@]}" > "$log.out" 2>&1
  wait "$PROCS_LAST" || status=$?
  out=$(grep -E '^run: ' "$log.out" | sed 's/^run: //')
  grep -vE '^(initialised|run:)' "$log.out" | sed 's/^/  /'
  cat "$log"
  [ -n "$out" ] && echo "soak: history $(stat -c %s "$out/history.jsonl") bytes"
  echo "soak: runs/ $(du -sb runs | cut -f1) bytes, exit $status"
  rm -f "$log" "$log.out"
  return "$status"
}

rc=0
segment postgres rr terminate,reset,delay,timeout || rc=1
segment postgres ser terminate,reset,delay,timeout || rc=1
segment turso-mvcc si "" || rc=1
exit "$rc"
