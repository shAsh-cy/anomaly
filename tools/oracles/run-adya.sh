#!/usr/bin/env bash
# Check an Anomaly history with adya on its item projection and print a
# normalised JSON verdict:
#   {"checker":"adya","version":"...","model":"...","status":"valid|invalid|unknown|error","anomalies":[...]}
# Usage: tools/oracles/run-adya.sh HISTORY.jsonl [MODEL]   (default model: serializable)
# Needs the anomaly binary (ANOMALY_BIN, default $CARGO_TARGET_DIR/release/anomaly or target/release/anomaly).
set -euo pipefail
. "$(dirname "$0")/env.sh"
HIST="${1:?usage: run-adya.sh HISTORY.jsonl [MODEL]}"
MODEL="${2:-serializable}"
BIN="${ANOMALY_BIN:-${CARGO_TARGET_DIR:-$(dirname "$0")/../../target}/release/anomaly}"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
"$BIN" convert "$HIST" --to elle -o "$TMP/h.edn"
set +e
adya check --model list-append -c "$MODEL" --json "$TMP/h.edn" > "$TMP/out.json" 2> "$TMP/err.txt"
CODE=$?
set -e
case $CODE in
  0) STATUS=valid ;;
  1) STATUS=invalid ;;
  2) STATUS=unknown ;;
  *) STATUS=error ;;
esac
VERSION=$(adya --version | awk '{print $2}')
ANOMS=$(node -e 'const fs=require("fs");let a=[];try{a=JSON.parse(fs.readFileSync(process.argv[1],"utf8")).anomaly_types||[]}catch{};process.stdout.write(JSON.stringify([...new Set(a)].sort()))' "$TMP/out.json")
printf '{"checker":"adya","version":"%s","model":"%s","status":"%s","anomalies":%s}\n' "$VERSION" "$MODEL" "$STATUS" "$ANOMS"
