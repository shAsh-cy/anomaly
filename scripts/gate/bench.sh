#!/usr/bin/env bash
# Gate stage: benchmarks (ADR 0031).
#   smoke  small sizes, one run, quiet-host guard off, results marked
#          smoke and discarded. Runs in `make full`; never waits.
#   full   the committed evidence: families A, C and D at 1,000 to
#          1,000,000 operations, five runs each, every run behind the
#          quiet-host guard, adya and Elle on family D; then the
#          generated documents. Run it only on a quiet host.
# Environment for full: BENCH_MAX_LOAD (default 1.0), BENCH_MAX_WAIT
# (seconds, default 600), BENCH_ELLE_HEAP (default 4g), BENCH_TIMEOUT
# (seconds per adya or Elle run, default 900), ANOMALY_ELLE_JAR (Elle is
# recorded as not run when unset).
set -euo pipefail
. "$(dirname "$0")/lib-bin.sh"
case "${1:-smoke}" in
  smoke)
    out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
    "$BIN" bench --sizes 1000,10000 --runs 1 --smoke --adya-timeout 120 --elle-timeout 120 \
      --data "$out/data" --out "$out/b.json" ;;
  full)
    # Histories are regenerated so they match the current generator.
    rm -rf bench/data
    "$BIN" bench --sizes 1000,10000,100000,1000000 --runs 5 --families a,c,d \
      --data bench/data --out evidence/bench/bench.json \
      --adya-timeout "${BENCH_TIMEOUT:-900}" --elle-timeout "${BENCH_TIMEOUT:-900}" \
      --elle-heap "${BENCH_ELLE_HEAP:-4g}" \
      --max-load "${BENCH_MAX_LOAD:-1.0}" --max-wait "${BENCH_MAX_WAIT:-600}"
    # One file now holds every size; the older 1,000,000-operation file is
    # superseded.
    rm -f evidence/bench/bench-1m.json
    node scripts/gen/all.ts ;;
  *) echo "usage: bench.sh smoke|full" >&2; exit 2 ;;
esac
