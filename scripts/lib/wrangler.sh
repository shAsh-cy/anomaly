#!/usr/bin/env bash
# The only way this repository runs wrangler. Local simulation only:
# telemetry and the cf.json fetch are off, and commands that reach a
# Cloudflare account are refused (R5: no login, no deploy).
#
# As a command:  scripts/lib/wrangler.sh dev --local ...
# Sourced:       . scripts/lib/wrangler.sh; wrangler_safe dev --local ...
set -euo pipefail

export WRANGLER_SEND_METRICS=false
export CLOUDFLARE_CF_FETCH_ENABLED=false
export WRANGLER_NO_SKILLS_UPDATE_PROMPTS=true

WRANGLER_BIN="${WRANGLER_BIN:-$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)/node_modules/.bin/wrangler}"

# Subcommands that talk to an account or publish code.
WRANGLER_REFUSED=(login logout deploy publish versions deployments rollback secret secrets-store
  triggers whoami d1 r2 kv queues pages)

wrangler_safe() {
  local sub="${1:-}" r
  # The first word that is not an option is the subcommand.
  for a in "$@"; do
    case "$a" in -*) ;; *) sub="$a"; break ;; esac
  done
  for r in "${WRANGLER_REFUSED[@]}"; do
    if [[ "$sub" == "$r" ]]; then
      echo "wrangler: '$sub' is refused in this repository (local simulation only; see docs/adr/0005-local-only-build.md)" >&2
      return 3
    fi
  done
  if [[ "$sub" != "dev" && "$sub" != "types" && "$sub" != "telemetry" && "$sub" != "--version" && "$sub" != "-v" ]]; then
    echo "wrangler: '$sub' is not on the allowed list (dev, types, telemetry, --version)" >&2
    return 3
  fi
  [[ -x "$WRANGLER_BIN" ]] || { echo "wrangler: not installed; run npm ci at the repository root" >&2; return 1; }
  "$WRANGLER_BIN" "$@"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  wrangler_safe "$@"
fi
