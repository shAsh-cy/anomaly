#!/usr/bin/env bash
# Install the adya checker (crates.io, pinned version) into ~/.cargo/bin.
set -euo pipefail
. "$(dirname "$0")/env.sh"
VERSION="${ADYA_VERSION:-0.1.0}"
if command -v adya >/dev/null && adya --version | grep -qx "adya $VERSION"; then
  echo "adya $VERSION already installed"
  exit 0
fi
cargo install --locked adya --version "$VERSION"
adya --version
