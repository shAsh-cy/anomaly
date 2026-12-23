#!/usr/bin/env bash
# Check an Anomaly history with elle-cli on its item projection and print
# a normalised JSON verdict:
#   {"checker":"elle","model":"...","status":"valid|invalid|unknown|timeout|out-of-memory|error|not-run",
#    "timeout_s":N,"heap":"..."}
# Usage: tools/oracles/run-elle.sh HISTORY.jsonl [MODEL]   (default model: serializable)
# Limits: ANOMALY_ELLE_TIMEOUT (seconds, default 300), ANOMALY_ELLE_HEAP
# (-Xmx, default 1g). The EDN is given to Elle without :index (ADR 0025).
# Needs ANOMALY_ELLE_JAR (see install-elle.sh); prints status not-run without it.
set -euo pipefail
. "$(dirname "$0")/env.sh"
HIST="${1:?usage: run-elle.sh HISTORY.jsonl [MODEL]}"
MODEL="${2:-serializable}"
LIMIT="${ANOMALY_ELLE_TIMEOUT:-300}"
HEAP="${ANOMALY_ELLE_HEAP:-1g}"
emit() {
  printf '{"checker":"elle","model":"%s","status":"%s","timeout_s":%s,"heap":"%s"}\n' \
    "$MODEL" "$1" "$LIMIT" "$HEAP"
}
if [ -z "${ANOMALY_ELLE_JAR:-}" ] || [ ! -f "$ANOMALY_ELLE_JAR" ]; then
  emit not-run
  exit 0
fi
BIN="${ANOMALY_BIN:-${CARGO_TARGET_DIR:-$(dirname "$0")/../../target}/release/anomaly}"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
"$BIN" convert "$HIST" --to elle -o "$TMP/full.edn"
sed -E 's/^\{:index [0-9]+, /{/' "$TMP/full.edn" > "$TMP/h.edn"
set +e
timeout --kill-after=10 "$LIMIT" java "-Xmx$HEAP" -XX:+ExitOnOutOfMemoryError -XX:+UseSerialGC \
  -jar "$ANOMALY_ELLE_JAR" --model list-append --consistency-models "$MODEL" "$TMP/h.edn" \
  > "$TMP/out.txt" 2> "$TMP/err.txt"
CODE=$?
set -e
if [ "$CODE" = 124 ] || [ "$CODE" = 137 ]; then
  emit timeout
elif grep -q OutOfMemoryError "$TMP/err.txt" "$TMP/out.txt"; then
  emit out-of-memory
else
  case "$(awk -F'\t' 'NF>1{gsub(/ /,"",$2); print $2; exit}' "$TMP/out.txt")" in
    true) emit valid ;;
    false) emit invalid ;;
    :unknown|unknown) emit unknown ;;
    *) emit error ;;
  esac
fi
