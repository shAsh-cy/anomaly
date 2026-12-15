#!/usr/bin/env bash
# Gate stage: fuzz (docs/FUZZING.md).
#   smoke:        every target for 60 s (make full, via make fuzz-smoke)
#   long SECONDS: every target for SECONDS
# Each target runs with -rss_limit_mb=1024, one job and one worker, on the
# committed seeds (fuzz/seeds/<target>, read only) plus a working corpus
# in fuzz/corpus/<target> (git-ignored). Any crash, leak, timeout or
# out-of-memory report fails the stage; libFuzzer writes the input to
# fuzz/artifacts/<target>/ and its log to fuzz/corpus/.logs/<target>/.
# Environment: FUZZ_TARGETS (space-separated subset), FUZZ_TIMEOUT
# (seconds per input before libFuzzer calls it a hang, default 30).
set -euo pipefail
cd "$(dirname "$0")/../.."
case ":$PATH:" in *":$HOME/.cargo/bin:"*) ;; *) PATH="$HOME/.cargo/bin:$PATH" ;; esac

usage() { echo "usage: $0 smoke | long SECONDS" >&2; exit 2; }
case "${1:-}" in
  smoke) secs=60 ;;
  long) [[ "${2:-}" =~ ^[1-9][0-9]*$ ]] || usage; secs=$2 ;;
  *) usage ;;
esac

if ! command -v cargo >/dev/null 2>&1 || ! cargo +nightly --version >/dev/null 2>&1; then
  echo "fuzz: the nightly Rust toolchain is required (rustup toolchain install nightly)" >&2
  exit 1
fi
if ! cargo +nightly fuzz --version >/dev/null 2>&1; then
  echo "fuzz: cargo-fuzz is required (cargo +nightly install --locked cargo-fuzz)" >&2
  exit 1
fi

targets=${FUZZ_TARGETS:-"history_jsonl elle_edn elle_json check_structured oracle_diff wasm_api"}
root="$PWD/fuzz"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
host=$(rustc +nightly -vV | sed -n 's/^host: //p')
# check_structured and oracle_diff run without AddressSanitizer: the
# checker and the oracle are safe Rust, and ASan made the oracle about ten
# times slower. Their own target directory keeps the two flag sets from
# rebuilding each other's dependencies.
nosan() { [ "$1" = check_structured ] || [ "$1" = oracle_diff ]; }
sanitizer() { if nosan "$1"; then echo none; else echo address; fi; }
tdir() { if nosan "$1"; then echo "$root/target/nosan"; else echo "$root/target"; fi; }
for t in $targets; do
  echo "fuzz: building $t"
  (cd "$root" && CARGO_TARGET_DIR="$(tdir "$t")" \
    cargo +nightly fuzz build --release --sanitizer "$(sanitizer "$t")" "$t")
done
# libFuzzer with -jobs writes fuzz-0.log into its working directory, so
# each target runs from its own log directory under the ignored corpus.
failed=()
for t in $targets; do
  logs="$root/corpus/.logs/$t"
  rm -rf "$logs"
  mkdir -p "$root/corpus/$t" "$root/artifacts/$t" "$logs"
  echo "fuzz: running $t for $secs s"
  if ! (cd "$logs" && "$(tdir "$t")/$host/release/$t" "$root/corpus/$t" "$root/seeds/$t" \
      -max_total_time="$secs" -rss_limit_mb=1024 -timeout="${FUZZ_TIMEOUT:-30}" \
      -jobs=1 -workers=1 -print_final_stats=1 -artifact_prefix="$root/artifacts/$t/" \
      >run.log 2>&1); then
    tail -n 40 "$logs"/fuzz-0.log >&2 || true
    failed+=("$t")
  fi
  grep -hE '^Done |^stat::peak_rss_mb' "$logs"/fuzz-0.log || true
  grep -hE 'DONE ' "$logs"/fuzz-0.log | tail -n 1 || true
done
if ((${#failed[@]})); then
  echo "fuzz: FAILED: ${failed[*]} (inputs in fuzz/artifacts/<target>/)" >&2
  exit 1
fi
echo "fuzz: all targets ran $secs s without a crash"
