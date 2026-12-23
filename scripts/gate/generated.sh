#!/usr/bin/env bash
# Gate stage: generated docs and UI data match the committed evidence.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
node scripts/gen/all.ts --check
node --test scripts/gen/validate.test.ts scripts/gen/benchmarks.test.ts
