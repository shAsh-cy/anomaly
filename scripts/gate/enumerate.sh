#!/usr/bin/env bash
# Gate stage: brute-force soundness gate (docs/theory/ENUMERATION.md).
#   bounded: make check, exhaustive tiny and deletes bounds
#   wide:    make full, exhaustive small and wide bounds
#   random:  make full, random adversarial histories
# Every set asserts zero soundness violations (R2).
set -euo pipefail
cd "$(dirname "$0")/../.."
run() { cargo test --release --locked -q -p anomaly-oracle-brute --test soundness_gate -- --ignored --exact "$@"; }
case "${1:-bounded}" in
  bounded) run gate_tiny gate_deletes ;;
  wide) run gate_small gate_wide ;;
  random) ANOMALY_RANDOM_COUNT="${ANOMALY_RANDOM_COUNT:-1000000}" run gate_random ;;
  *) echo "usage: $0 bounded|wide|random" >&2; exit 2 ;;
esac
