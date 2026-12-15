#!/usr/bin/env bash
# Line coverage gate: at least 80% per language.
set -euo pipefail
cd "$(dirname "$0")/../.."
# The workspace tests include the PostgreSQL integration tests; stop the
# clusters they start (ADR 0014).
. tools/oracles/env.sh
. scripts/lib/pg.sh
pg_track
trap pg_stop_started EXIT
cargo llvm-cov --workspace --locked --fail-under-lines 80 --summary-only \
  --ignore-filename-regex '(anomaly-cli/src/main.rs|/tests/)'
npm run --silent coverage
