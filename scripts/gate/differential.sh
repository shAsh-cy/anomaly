#!/usr/bin/env bash
# Gate stage: Anomaly against adya and Elle on family D histories
# (reference-engine runs at every level, plus the committed local
# PostgreSQL histories), per model.
#
#   scripts/gate/differential.sh          500 engine histories of 10 to
#                                         1,000 operations (make check).
#                                         Deterministic: fails if the
#                                         committed comparison changes.
#   scripts/gate/differential.sh full     10,000 engine histories of 10 to
#                                         5,000 operations (make full),
#                                         written to evidence/differential/full.json.
#
# Needs adya (tools/oracles/install-adya.sh) and elle-cli
# (tools/oracles/install-elle.sh). Elle runs in JVMs started by the
# anomaly binary, which stops them on exit.
set -euo pipefail
. "$(dirname "$0")/lib-bin.sh"
. scripts/lib/procs.sh
procs_init gate-differential
mode="${1:-check}"
if [[ -z "${ANOMALY_ELLE_JAR:-}" || ! -f "$ANOMALY_ELLE_JAR" ]]; then
  echo "differential: elle-cli is not installed; run tools/oracles/install-elle.sh" >&2
  exit 1
fi
pg=(evidence/differential/pg/*.jsonl)
case "$mode" in
  check)
    procs_spawn "$BIN" differential --count 500 --min-ops 10 --max-ops 1000 --jobs 3 --elle-skip refdb-ru \
      --elle-timeout 300 --elle-heap 1g --elle-cycle-search-ms 1000 --elle-crosscheck 10 --out evidence/differential --name results.json "${pg[@]}"
    wait "$PROCS_LAST"
    git diff --exit-code -- evidence/differential/
    if [[ -n "$(git status --porcelain -- evidence/differential/)" ]]; then
      git status --porcelain -- evidence/differential/
      echo "differential: new files under evidence/differential/" >&2
      exit 1
    fi
    ;;
  full)
    procs_spawn "$BIN" differential --count 10000 --min-ops 10 --max-ops 5000 --jobs 3 \
      --elle-timeout 300 --elle-heap 1g --elle-cycle-search-ms 1000 --elle-crosscheck 200 --out evidence/differential --name full.json --brief "${pg[@]}"
    wait "$PROCS_LAST"
    ;;
  *)
    echo "usage: scripts/gate/differential.sh [check|full]" >&2
    exit 2
    ;;
esac
