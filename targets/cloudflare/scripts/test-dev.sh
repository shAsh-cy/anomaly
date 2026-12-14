#!/usr/bin/env bash
# Integration test for the Worker under `wrangler dev` (local workerd only).
# Starts wrangler on a free port with a generated secret and fresh state,
# runs scripts/dev-cases.mjs against both backends, then stops wrangler by
# its PID. Exits non-zero on any failure. Never contacts Cloudflare: no
# login, no deploy, metrics and cf.json fetching disabled.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
wrangler="$root/node_modules/.bin/wrangler"
[[ -x "$wrangler" ]] || { echo "test-dev: wrangler not installed; run npm install at the repo root" >&2; exit 1; }

work="$(mktemp -d "${TMPDIR:-/tmp}/anomaly-worker-dev.XXXXXX")"
pid=""
cleanup() {
  if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 1 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
    kill -9 "$pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT

secret="$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')"
umask 077
printf 'WORKER_SECRET=%s\n' "$secret" > "$work/dev.vars"
port="$(node -e 'const s=require("node:net").createServer();s.listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close();});')"

export WRANGLER_SEND_METRICS=false CLOUDFLARE_CF_FETCH_ENABLED=false WRANGLER_NO_SKILLS_UPDATE_PROMPTS=true
cd "$here"
"$wrangler" dev --local --ip 127.0.0.1 --port "$port" --persist-to "$work/state" \
  --env-file "$work/dev.vars" --show-interactive-dev-session=false > "$work/wrangler.log" 2>&1 &
pid=$!

base="http://127.0.0.1:$port"
ready=0
for _ in $(seq 1 120); do
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  code="$(curl -s -o /dev/null -w '%{http_code}' -X POST "$base/" || true)"
  if [[ "$code" == "404" ]]; then ready=1; break; fi
  sleep 0.5
done
if [[ "$ready" != 1 ]]; then
  echo "test-dev: wrangler did not become ready; log follows" >&2
  cat "$work/wrangler.log" >&2
  exit 1
fi

BASE_URL="$base" WORKER_SECRET_VALUE="$secret" \
  FIXTURE="$root/docs/schema/worker-contract.fixture.json" \
  node "$here/scripts/dev-cases.mjs"
