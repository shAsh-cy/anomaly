#!/usr/bin/env bash
# Gate stage: brute-force soundness gate (docs/theory/ENUMERATION.md).
#   bounded: make check, exhaustive tiny and deletes bounds, the small
#            syntactic sets, and the seeded oracle_diff property
#   wide:    make full, exhaustive small and wide bounds and the wider
#            syntactic sets
#   random:  make full, random adversarial histories
# Every set asserts zero soundness violations (R2).
set -euo pipefail
cd "$(dirname "$0")/../.."
ob() { cargo test --release --locked -q -p anomaly-oracle-brute "$@"; }
run() { ob --test soundness_gate -- --ignored --exact "$@"; }
case "${1:-bounded}" in
  bounded)
    run gate_tiny gate_deletes gate_syntax_bounded syntax_set_contains_the_fuzzing_p0s
    ob --lib -- --ignored --exact syntax::tests::excluded_results_are_inconsistent_everywhere
    ob --test oracle_diff -- --ignored --exact oracle_diff_gate
    ;;
  wide) run gate_small gate_wide gate_syntax_wide ;;
  random) ANOMALY_RANDOM_COUNT="${ANOMALY_RANDOM_COUNT:-1000000}" run gate_random ;;
  *) echo "usage: $0 bounded|wide|random" >&2; exit 2 ;;
esac
