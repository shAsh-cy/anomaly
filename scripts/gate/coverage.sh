#!/usr/bin/env bash
# Line coverage gate: at least 80% per language.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo llvm-cov --workspace --locked --fail-under-lines 80 --summary-only \
  --ignore-filename-regex '(anomaly-cli/src/main.rs|/tests/)'
npm run --silent coverage
