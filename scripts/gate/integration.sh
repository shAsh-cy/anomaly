#!/usr/bin/env bash
# Gate stage: integration tests against local PostgreSQL, SQLite and Turso.
# ANOMALY_PG_BIN comes from tools/oracles/env.sh; without it the
# PostgreSQL tests would skip, so this stage refuses to run.
set -euo pipefail
cd "$(dirname "$0")/../.."
. tools/oracles/env.sh
if [ ! -x "${ANOMALY_PG_BIN:-}/postgres" ]; then
  echo "integration: PostgreSQL not found; set ANOMALY_PG_BIN" >&2
  exit 1
fi
XDG_STATE_HOME=$(mktemp -d) cargo test --locked -q -p anomaly-adapters -p anomaly-runner -p anomaly-faultproxy -p anomaly-cli
# Reference-engine cross-check of the checker: no false positives (R2).
cargo test --locked --release -q -p anomaly-core --test refdb_crosscheck
