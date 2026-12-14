#!/usr/bin/env bash
# Gate stage: Playwright end-to-end tests of the web UI in both themes.
set -euo pipefail
cd "$(dirname "$0")/../.."
web/scripts/build-wasm.sh >/dev/null
cd web
scripts/pw-env.sh npx --no-install playwright test
