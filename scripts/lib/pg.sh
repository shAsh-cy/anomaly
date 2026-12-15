# Sourced by gate stages and scripts that may start PostgreSQL clusters of
# this checkout (ADR 0014). `pg_track` records which of the checkout's
# clusters are running now; `pg_stop_started` stops every cluster of the
# checkout that is running but was not running at `pg_track`, so a stage
# leaves the machine as it found it. Needs ANOMALY_PG_BIN
# (tools/oracles/env.sh).

PG_ROOT="$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)"
PG_BEFORE=""

# Data directories of running clusters under the checkout's .local-data.
pg_running() {
  local f pid
  while IFS= read -r f; do
    pid=$(head -n 1 "$f" 2>/dev/null) || continue
    kill -0 "$pid" 2>/dev/null && dirname "$f"
  done < <(find "$PG_ROOT/.local-data" -name postmaster.pid 2>/dev/null)
  return 0
}

pg_track() {
  PG_BEFORE=$(pg_running)
}

pg_stop_started() {
  local rc=$? d
  for d in $(pg_running); do
    if ! grep -qxF "$d" <<<"$PG_BEFORE"; then
      "$ANOMALY_PG_BIN/pg_ctl" stop -m fast -D "$d" >/dev/null 2>&1 || true
    fi
  done
  return "$rc"
}
