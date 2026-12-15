#!/usr/bin/env bash
# Gate stage: tests of the shell libraries (wrangler guard, process
# cleanup).
set -euo pipefail
cd "$(dirname "$0")/../.."
for t in scripts/tests/*.sh; do "$t"; done
