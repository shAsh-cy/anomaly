#!/usr/bin/env bash
# Gate stage: Worker tests under wrangler dev (local simulation only).
set -euo pipefail
cd "$(dirname "$0")/../.."
export WRANGLER_SEND_METRICS=false CLOUDFLARE_CF_FETCH_ENABLED=false WRANGLER_NO_SKILLS_UPDATE_PROMPTS=true
targets/cloudflare/scripts/test-dev.sh
