#!/usr/bin/env bash
# Build elle-cli (Jepsen's Elle as a command-line tool, by ligurio) into
# ~/.local/opt/elle-cli with Leiningen. Root-free and idempotent: when the
# jar exists and was built from the pinned commit, it only prints versions.
#
# Pin: tag 0.1.11 of https://github.com/ligurio/elle-cli, resolved to the
# commit below. The script checks out the commit, never the tag.
#
# Output: ~/.local/opt/elle-cli/elle-cli.jar, ~/.local/opt/elle-cli/COMMIT,
# the source tree under ~/.local/opt/elle-cli/src (its test histories are
# read by `anomaly elle-reference`). tools/oracles/env.sh exports
# ANOMALY_ELLE_JAR when the jar exists.
set -euo pipefail
TAG="0.1.11"
COMMIT="e63ee8036a9d94fd33a440c90d7855b1d702e460"
DEST="${ELLE_CLI_DEST:-$HOME/.local/opt/elle-cli}"
. "$(dirname "$0")/env.sh"
command -v git >/dev/null || { echo "git is required" >&2; exit 2; }
command -v lein >/dev/null || { echo "Leiningen (lein) is required" >&2; exit 2; }
command -v java >/dev/null || { echo "a JDK is required" >&2; exit 2; }
SRC="$DEST/src"
JAR="$DEST/elle-cli.jar"

versions() {
  echo "java: $(java -version 2>&1 | head -n 1)"
  echo "leiningen: $(lein version 2>/dev/null | tail -n 1)"
  echo "elle-cli: tag $TAG, commit $(cat "$DEST/COMMIT")"
  echo "elle: $(grep -o 'elle "[^"]*"' "$SRC/project.clj" | head -n 1)"
  echo "jar: $JAR ($(sha256sum "$JAR" | cut -c1-16))"
}

if [ -f "$JAR" ] && [ -f "$DEST/COMMIT" ] && [ "$(cat "$DEST/COMMIT")" = "$COMMIT" ] \
  && [ "$(git -C "$SRC" rev-parse HEAD 2>/dev/null)" = "$COMMIT" ]; then
  echo "elle-cli already built at the pinned commit"
  versions
  exit 0
fi

mkdir -p "$DEST"
if [ ! -d "$SRC/.git" ]; then
  git clone --quiet https://github.com/ligurio/elle-cli "$SRC"
fi
if ! git -C "$SRC" cat-file -e "$COMMIT^{commit}" 2>/dev/null; then
  git -C "$SRC" fetch --quiet --tags origin
fi
git -C "$SRC" checkout --quiet --detach "$COMMIT"
[ "$(git -C "$SRC" rev-parse HEAD)" = "$COMMIT" ] || { echo "checkout failed" >&2; exit 1; }
(cd "$SRC" && LEIN_JVM_OPTS="-Xmx1g" lein uberjar)
BUILT=$(ls "$SRC"/target/elle-cli-*-standalone.jar | head -n 1)
cp "$BUILT" "$JAR.tmp"
mv "$JAR.tmp" "$JAR"
echo "$COMMIT" > "$DEST/COMMIT"
echo "built $JAR"
versions
