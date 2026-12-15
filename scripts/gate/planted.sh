#!/usr/bin/env bash
# Gate stage: planted bugs in the reference engine.
# small: 2 seeds per configuration, results discarded; full: regenerate
# the committed table and fail if it changed. `plant` exits 1 on any
# Anomaly detection in an unmutated control (a false positive).
set -euo pipefail
. "$(dirname "$0")/lib-bin.sh"
case "${1:-small}" in
  small)
    out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
    "$BIN" plant --seeds 2 --budget 60 --out "$out" ;;
  full)
    "$BIN" plant --seeds 20 --budget 200 --out evidence/planted
    git diff --exit-code -- evidence/planted/results.json evidence/planted/histories
    node scripts/gen/all.ts ;;
  *) echo "usage: planted.sh small|full" >&2; exit 2 ;;
esac
