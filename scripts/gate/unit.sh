#!/usr/bin/env bash
# Gate stage: workspace unit and integration tests (cargo test). The
# PostgreSQL tests among them start this checkout's clusters (ADR 0014);
# stop the ones this stage started, also on failure.
set -euo pipefail
cd "$(dirname "$0")/../.."
. tools/oracles/env.sh
. scripts/lib/pg.sh
pg_track
trap pg_stop_started EXIT
cargo test --workspace --locked -q
