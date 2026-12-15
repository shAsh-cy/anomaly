#!/usr/bin/env bash
# List processes that a script registered (scripts/lib/procs.sh) and that
# are still alive, plus PostgreSQL clusters running from this checkout's
# .local-data. Exit 1 if there is any; print nothing and exit 0 otherwise.
# `--stop` stops them (clusters with pg_ctl stop -m fast).
set -euo pipefail
root="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
. "$root/scripts/lib/procs.sh"
. "$root/tools/oracles/env.sh"
stop=0; [[ "${1:-}" == "--stop" ]] && stop=1
found=0
shopt -s nullglob
for f in "$root"/.local-data/run/*.pids; do
  owner=${f##*.local-data/run/}; owner=${owner%.pids}; owner_pid=${owner##*.}
  while read -r pid; do
    [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null || continue
    found=1
    echo "registered: pid $pid ($(tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null | cut -c1-120)) from $owner"
    [[ $stop == 1 ]] && procs_stop "$pid"
  done < "$f"
  # A run file whose script is gone and whose processes are stopped is stale.
  if ! kill -0 "$owner_pid" 2>/dev/null; then
    [[ $stop == 1 || $found == 0 ]] && rm -f "$f"
  fi
done
while IFS= read -r pidfile; do
  data=$(dirname "$pidfile")
  pid=$(head -n 1 "$pidfile")
  kill -0 "$pid" 2>/dev/null || continue
  found=1
  echo "postgres: pid $pid, data $data"
  [[ $stop == 1 ]] && "$ANOMALY_PG_BIN/pg_ctl" stop -m fast -D "$data" >/dev/null
done < <(find "$root/.local-data" -name postmaster.pid 2>/dev/null)
if [[ $found == 1 && $stop == 0 ]]; then exit 1; fi
exit 0
