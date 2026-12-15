#!/usr/bin/env bash
# Gate stage: Anomaly against adya on family D histories (reference engine
# seeds and committed local PostgreSQL histories). Deterministic: fails if
# the committed comparison changes.
set -euo pipefail
. "$(dirname "$0")/lib-bin.sh"
"$BIN" differential --seeds 20 --budget 100 --out evidence/differential evidence/differential/pg/*.jsonl
git diff --exit-code -- evidence/differential/results.json
