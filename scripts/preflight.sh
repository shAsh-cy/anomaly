#!/usr/bin/env bash
# Preflight: reports the tools the build needs and their versions.
# Installs nothing; see docs/STATUS.md for how each was installed.
set -uo pipefail
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
. "$(dirname "$0")/../tools/oracles/env.sh"
missing=0
need() { if command -v "$1" >/dev/null 2>&1; then printf '%-14s %s\n' "$1" "$($1 $2 2>&1 | head -1)"; else printf '%-14s MISSING\n' "$1"; missing=1; fi; }
need git --version; need make --version; need cc --version; need curl --version
need tar --version; need unzip -v; need node --version; need npm --version
need rustc --version; need cargo --version; need cargo-llvm-cov "llvm-cov --version"
need cargo-deny "deny --version"; need cargo-fuzz "fuzz --version"; need adya --version
need wasm-opt --version; need gitleaks version; need java -version; need lein version
if [ -x "${ANOMALY_PG_BIN:-}/postgres" ]; then printf '%-14s %s\n' postgres "$("$ANOMALY_PG_BIN/postgres" --version)"; else echo "postgres       MISSING (set ANOMALY_PG_BIN)"; missing=1; fi
printf '%-14s %s\n' disk "$(df -h . | awk 'NR==2{print $4" free"}')"
printf '%-14s %s CPUs, %s\n' host "$(nproc)" "$(free -h | awk '/Mem:/{print $2" RAM"}')"
exit $missing
