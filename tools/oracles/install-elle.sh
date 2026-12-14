#!/usr/bin/env bash
# Build elle-cli (Jepsen's Elle as a command-line tool) into
# ~/.local/opt/elle-cli with Leiningen. Owner-run: the session that wrote
# this script was not permitted to clone or build third-party
# repositories, so it has never been executed here.
#
# Pin: ELLE_CLI_REF names a tag of https://github.com/ligurio/elle-cli.
# The resolved commit is written to ~/.local/opt/elle-cli/COMMIT; record
# it in docs/ORACLES.md after the first build and set ELLE_CLI_REF to that
# commit hash from then on.
#
# Afterwards: export ANOMALY_ELLE_JAR=~/.local/opt/elle-cli/elle-cli.jar
set -euo pipefail
REF="${ELLE_CLI_REF:-0.1.7}"
DEST="${ELLE_CLI_DEST:-$HOME/.local/opt/elle-cli}"
. "$(dirname "$0")/env.sh"
command -v git >/dev/null || { echo "git is required" >&2; exit 2; }
command -v lein >/dev/null || { echo "Leiningen (lein) is required" >&2; exit 2; }
command -v java >/dev/null || { echo "a JDK is required" >&2; exit 2; }
SRC="$DEST/src"
mkdir -p "$DEST"
if [ ! -d "$SRC/.git" ]; then
  git clone --quiet https://github.com/ligurio/elle-cli "$SRC"
fi
git -C "$SRC" fetch --quiet --tags origin
git -C "$SRC" checkout --quiet "$REF"
git -C "$SRC" rev-parse HEAD > "$DEST/COMMIT"
(cd "$SRC" && lein uberjar)
JAR=$(ls "$SRC"/target/elle-cli-*-standalone.jar | head -n 1)
cp "$JAR" "$DEST/elle-cli.jar"
echo "built $DEST/elle-cli.jar at commit $(cat "$DEST/COMMIT")"
echo "export ANOMALY_ELLE_JAR=$DEST/elle-cli.jar"
