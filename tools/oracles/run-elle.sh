#!/usr/bin/env bash
# Check an Anomaly history with elle-cli on its item projection and print
# a normalised JSON verdict:
#   {"checker":"elle","model":"...","status":"valid|invalid|unknown|error|not-run"}
# Usage: tools/oracles/run-elle.sh HISTORY.jsonl [MODEL]   (default model: serializable)
# Needs ANOMALY_ELLE_JAR (see install-elle.sh); prints status not-run without it.
set -euo pipefail
. "$(dirname "$0")/env.sh"
HIST="${1:?usage: run-elle.sh HISTORY.jsonl [MODEL]}"
MODEL="${2:-serializable}"
if [ -z "${ANOMALY_ELLE_JAR:-}" ] || [ ! -f "$ANOMALY_ELLE_JAR" ]; then
  printf '{"checker":"elle","model":"%s","status":"not-run","note":"elle-cli not installed"}\n' "$MODEL"
  exit 0
fi
BIN="${ANOMALY_BIN:-${CARGO_TARGET_DIR:-$(dirname "$0")/../../target}/release/anomaly}"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
"$BIN" convert "$HIST" --to elle -o "$TMP/h.edn"
OUT=$(java -jar "$ANOMALY_ELLE_JAR" --model list-append --consistency-models "$MODEL" "$TMP/h.edn" || true)
case "$(printf '%s' "$OUT" | awk -F'\t' 'NF>1{print $2; exit}')" in
  true) STATUS=valid ;;
  false) STATUS=invalid ;;
  :unknown|unknown) STATUS=unknown ;;
  *) STATUS=error ;;
esac
printf '{"checker":"elle","model":"%s","status":"%s"}\n' "$MODEL" "$STATUS"
