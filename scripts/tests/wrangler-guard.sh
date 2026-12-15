#!/usr/bin/env bash
# Test: scripts/lib/wrangler.sh refuses account and publish commands,
# disables telemetry for what it runs, and is the only way any tracked
# script or package.json runs wrangler.
set -euo pipefail
root="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL wrangler-guard: $*" >&2; exit 1; }

# A stand-in wrangler that records its environment and arguments.
cat > "$tmp/wrangler" <<'FAKE'
#!/usr/bin/env bash
echo "args=$*"
echo "metrics=${WRANGLER_SEND_METRICS:-unset} cf=${CLOUDFLARE_CF_FETCH_ENABLED:-unset}"
FAKE
chmod +x "$tmp/wrangler"
export WRANGLER_BIN="$tmp/wrangler"
unset WRANGLER_SEND_METRICS CLOUDFLARE_CF_FETCH_ENABLED || true

for cmd in login deploy publish "versions deploy" "secret put X" whoami "d1 execute db" logout rollback; do
  set +e
  # shellcheck disable=SC2086
  out=$("$root/scripts/lib/wrangler.sh" $cmd 2>&1); rc=$?
  set -e
  [[ $rc == 3 ]] || fail "'$cmd' exited $rc, expected 3"
  [[ "$out" != *args=* ]] || fail "'$cmd' reached wrangler"
done
set +e; out=$("$root/scripts/lib/wrangler.sh" --config x.toml deploy 2>&1); rc=$?; set -e
[[ $rc == 3 ]] || fail "deploy after an option exited $rc"

out=$("$root/scripts/lib/wrangler.sh" dev --local --port 1)
[[ "$out" == *"args=dev --local --port 1"* ]] || fail "dev not passed through: $out"
[[ "$out" == *"metrics=false cf=false"* ]] || fail "telemetry not disabled: $out"

# Every tracked file that starts wrangler goes through the guard.
bad=$(cd "$root" && git ls-files -- '*.sh' '*.mjs' '*.ts' '*.json' 'Makefile' \
  | grep -v -e '^scripts/lib/wrangler.sh$' -e '^scripts/tests/wrangler-guard.sh$' -e 'package-lock.json' -e '^docs/' \
  | xargs grep -nE '(^|[^a-zA-Z_./-])(npx +)?wrangler( |")+(dev|deploy|login|publish|whoami|versions|secret)|node_modules/\.bin/wrangler' 2>/dev/null \
  | grep -v 'scripts/lib/wrangler.sh' | grep -vE '^[^:]+:[0-9]+: *(#|//)' || true)
[[ -z "$bad" ]] || fail "wrangler started without the guard: $bad"
echo "ok wrangler-guard"
