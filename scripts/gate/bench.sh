#!/usr/bin/env bash
# Gate stage: benchmarks. smoke: small sizes, one run, discarded; full:
# regenerate the committed bench evidence (timings vary by host load).
set -euo pipefail
. "$(dirname "$0")/lib-bin.sh"
case "${1:-smoke}" in
  smoke)
    out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
    "$BIN" bench --sizes 1000,10000 --runs 1 --data "$out/data" --out "$out/b.json" ;;
  full)
    "$BIN" bench --sizes 1000,10000,100000 --runs 5 --data bench/data --out evidence/bench/bench.json --adya-timeout 900
    "$BIN" bench --sizes 1000000 --runs 5 --families d --data bench/data --out evidence/bench/bench-1m.json --adya-timeout 900
    node scripts/gen/all.ts ;;
  *) echo "usage: bench.sh smoke|full" >&2; exit 2 ;;
esac
