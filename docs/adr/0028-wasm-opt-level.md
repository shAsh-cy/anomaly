# 0028 wasm-opt level for the checker's WASM module

Status: accepted (Fix 1, workstream X4); to be confirmed by the rerun below

## Context

`web/scripts/build-wasm.sh` runs `wasm-opt -Oz` on the module. The browser
benchmark misses its "within 3 times native" target, so the question is
whether `-O3`, which optimises for speed rather than size, buys check time
for the bytes it costs.

## Method

`web/scripts/wasm-opt-compare.sh [out.json]` builds the module once, runs
`wasm-opt` at both levels with the flags `build-wasm.sh` uses, and in Node's
V8 (the engine Chromium uses) measures for each level:

- raw, gzip (level 9) and brotli (quality 11) bytes;
- synchronous compile time, the lower median of 7 compiles per level with
  the order alternating. V8 compiles WebAssembly functions lazily, so this
  is decoding and validation; code generation falls in the first check;
- per history, the first check of a fresh instance, then 6 rounds of 4
  warm checks, with the level that goes first alternating by round. The
  histories are those `make bench-ui` uses: P4-si-b-seed0 (402
  operations), a-10000 and d-100000 (serial, seed 1).

The committed result is `evidence/ui/wasm-opt.json`, written by
`web/scripts/wasm-opt-compare.sh` with no argument.

## Decision

Keep `-Oz`.

On the development host, heavily loaded by other work, three runs gave
nearly equal sizes (`-Oz` slightly smaller raw, `-O3` slightly smaller
brotli) and warm check times whose difference changed sign between runs
on every history: neither level was consistently faster. With no measurable speed
gain, the smaller raw module wins. The numbers from those runs are not
published here because they came from a loaded host; the rerun on a quiet
host is the record.

## Revisit when

`evidence/ui/wasm-opt.json` shows `-O3` warm checks faster on every
history by more than the spread of its own warm runs, at a brotli cost
under 5%. Then switch `build-wasm.sh` to `-O3` and update this record.
