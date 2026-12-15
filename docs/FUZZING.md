# Fuzzing

Coverage-guided fuzzing with cargo-fuzz (libFuzzer) of the untrusted-input
parsers, the checker against the brute-force oracle, and the WASM string
API. The crate lives in `fuzz/`; it is not a member of the main workspace
(the root `Cargo.toml` lists it under `exclude`, and `fuzz/Cargo.toml` has
its own empty `[workspace]`), so it has its own `fuzz/Cargo.lock` and never
changes the root one.

## Targets

| Target | Input | Property |
| --- | --- | --- |
| `history_jsonl` | arbitrary bytes | `read_history_from` (bytes) and `read_history` (when the bytes are UTF-8) with default `Limits` never panic and agree; a history that parses survives `write_history` then `read_history` unchanged |
| `elle_edn` | arbitrary bytes, lossy UTF-8 | `anomaly_history::elle::import_edn` with default `Limits` never panics, under `-rss_limit_mb=1024` |
| `elle_json` | arbitrary bytes, lossy UTF-8 | `anomaly_history::elle::import_json`, as above |
| `check_structured` | bytes decoded into a bounded history | `anomaly_core::check` with a step budget never panics; for every model it rules out, the oracle does not find a consistent completion (R2) |
| `oracle_diff` | bytes decoded into a small history of the syntactic space | as `check_structured`, on histories that need not come from any execution model (R2) |
| `wasm_api` | arbitrary bytes, lossy UTF-8, split at the first NUL into options and input | `anomaly_wasm::check_str` and `narrate_str` (called natively) never panic; `narrate_str` gets the report for ids 0 to 3 and the raw input |

Every target and the support library carry `#![forbid(unsafe_code)]`; the
`fuzz_target!` macro of libfuzzer-sys 0.4.13 compiles under it.

### check_structured

`fuzz/src/generate.rs` decodes the bytes with `arbitrary::Unstructured`
into a history of at most 12 transactions, 4 micro-operations each, on 2
tables, rows 1 to 4, `attr` 0 to 3. The bytes drive a serial simulation
(the shape of `anomaly_oracle_brute::random`), so most results are
plausible, then decide which results to corrupt (unknown, stale or dirty
trace, truncated, reordered, a foreign token appended; a predicate row
dropped, added, given another trace or another `attr`; an aggregate off by
1 to 3), the outcome (`ok`, `fail`, `info` or no completion) and whether a
transaction that did not commit was applied. Every micro-operation kind
occurs (item read with and without `FOR UPDATE`, append, move, insert,
delete, upsert, predicate read, `COUNT` and `SUM`); the unit test
`decodes_within_bounds_and_round_trips` checks the bounds, that every kind
and outcome is generated, and that every history round-trips through the
JSONL writer and reader. Tokens are unique and `wbit` and `grp` are fixed
per row, as the spec requires.

`fuzz/src/oracle.rs` runs the checker with `step_budget` 20,000 and no
clock. For each model it reports `Inconsistent`, it asks
`anomaly_oracle_brute::decide_model`; an answer of `Consistent` is a
soundness violation and the target panics with the model and the history
as JSONL. `TooLarge` decides nothing and is skipped, as in the soundness
harness. "Small enough for the oracle" means, here:

- at most 12 transactions (the oracle's default `max_txns`);
- a completion bound of 4,000 shared by the models the checker rules out
  (at least 500 each). The oracle builds a DSG per completion by plain
  depth-first search, a few hundred microseconds each, so the default
  bound of 2,000,000 would take minutes per input;
- at most 8 writes to any one row and at most 6 transactions with an
  unknown outcome (`info` or no completion), checked before the oracle is
  called (`oracle_sized`). The completion bound does not bound all of the
  oracle's work (see "Oracle running time" below), and without this check
  single inputs ran for minutes.

Histories outside these bounds still go through the checker (the
never-panic property); only the oracle comparison is skipped and counted.

The documented oracle limitation (`docs/theory/SOUNDNESS.md`, "Limitation
at read-uncommitted") is excluded at read-uncommitted only. Detection
(`rolled_back_dirty_write`): some row has two traces observed by `ok`
transactions (item reads, upsert results, predicate-read rows) that are
not prefixes of one another, and one of them holds a token that the other
lacks and that was written by a transaction with no `ok` completion
(`fail`, `info` or none). On that shape the oracle keeps one chain per row
and can only answer inconsistent, so the exclusion cannot hide a
violation: it skips comparisons whose oracle answer would be
`Inconsistent` anyway. The `tally` replay confirms this on fuzzed inputs
(see Results). Other models are compared on the same histories.

### oracle_diff

`anomaly_oracle_brute::syntax::from_bytes` reads one choice per byte
(`byte % n`, 0 once the bytes run out, so every byte string decodes):
1 to 4 transactions of 1 to 3 micro-operations of any kind, on 1 to 3
rows of table 0, row `r` in group `r % 2` with `wbit` `(r - 1) / 2`
(weights counted from 2^0 within each group, as the workload generator
assigns them; one draw in 16 gives rows 1 and 3, both in group 1, the
same weight), `attr` 0 to 2, two predicates with any bounds and an
optional group, every outcome (`ok`, `fail`, `info`, none), any
real-time order of invocations and completions, and processes and
sessions shared between transactions that run one after another.
Results of `ok` transactions come, 7 draws in 8, from what some
completion can produce (the domains of the syntactic set,
`docs/theory/ENUMERATION.md`) and otherwise from the full space (any
token sequence of the row, any `attr`, `COUNT` up to the rows plus one,
`SUM` with extra low bits). Unlike `check_structured`, nothing is
simulated: dirty writes, partial application of an unfinished
transaction, and orders no engine produces are all in the space.

The comparison is `fuzz/src/oracle.rs`, as for `check_structured`. The
same property runs as a seeded proptest
(`crates/anomaly-oracle-brute/tests/oracle_diff.rs`, ChaCha seed
`[7; 32]`, inputs of 0 to 159 bytes, oracle bound 200,000 per model):
300 cases with the unit tests, 100,000 in the bounded gate stage
(`scripts/gate/enumerate.sh bounded`, 4.8 s in release).

## Running

Requirements: the nightly toolchain and cargo-fuzz 0.13.2
(`cargo +nightly install --locked cargo-fuzz`).

- Gate: `make fuzz-smoke` runs `scripts/gate/fuzz.sh smoke`, every target
  for 60 s. `scripts/gate/fuzz.sh long SECONDS` runs every target for
  SECONDS. Both use `-rss_limit_mb=1024 -timeout=30 -jobs=1 -workers=1`,
  fail on any crash, timeout or out-of-memory report, and fail with a
  message if nightly or cargo-fuzz is missing. `FUZZ_TARGETS` selects a
  subset; `FUZZ_TIMEOUT` changes the per-input timeout.
- One target by hand:
  `cd fuzz && cargo +nightly fuzz run --release check_structured corpus/check_structured seeds/check_structured -- -rss_limit_mb=1024`.
- Replay a `check_structured` input (prints the history and the
  comparison): `cd fuzz && ANOMALY_FUZZ_INPUT=path cargo +nightly test --release --test replay -- --ignored --nocapture replay`.
  Tally a corpus: `ANOMALY_FUZZ_CORPUS=dir ... tally`.
- Unit tests of the generator and the comparison: `cd fuzz && cargo +nightly test --lib`.
- `oracle_diff` by hand: `FUZZ_TARGETS=oracle_diff scripts/gate/fuzz.sh long SECONDS`.

Corpora: `fuzz/seeds/<target>/` is committed (194 files, 402 KB, regenerated by `node fuzz/seeds.ts` whenever the
committed histories change; histories of an older format version are
skipped until the evidence is regenerated; the runs below used earlier sets of 186 files) and read
only during runs; `fuzz/corpus/<target>/` is the working corpus and
`fuzz/artifacts/` holds crash inputs, both git-ignored. `node
fuzz/seeds.ts` regenerates the seeds from committed histories: the web
fixtures (`web/src/fixtures/histories`, the scenario files with their
histories and reports) and up to 6 histories from each `evidence/`
history directory, cut to the header and 24 operations. Elle EDN and JSON
seeds are the list-append item projection of the same histories; the
`check_structured` and `oracle_diff` seeds are fixed pseudo-random bytes (MT19937, seed
20261215; 32 files each, `oracle_diff` drawn after `check_structured`). The script is deterministic and fails above 2 MiB; it is
type-checked with `tsc -p fuzz/tsconfig.json` and linted with ESLint. `crates/*/tests` hold no history files (their histories are
built in code), so none come from there.

## Results (2026-12-15)

Host: 6 CPUs shared with other workstreams, load average 17 to 50 during
the runs. Builds are `cargo fuzz build --release` (debug assertions off; ASan on
except for `check_structured`).
Counts are libFuzzer's final statistics (`-print_final_stats=1`); `cov`
is edge coverage and `ft` coverage features at the end of the run.

| Target | Duration | Executions | exec/s | cov | ft | Corpus | Peak RSS | Crashes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `history_jsonl` | 661 s | 350,216 | 529 | 4,741 | 16,698 | 1,622 | 459 MB | 0 |
| `elle_edn` | 661 s | 740,576 | 1,120 | 1,072 | 4,602 | 1,176 | 481 MB | 0 |
| `elle_json` | 661 s | 809,832 | 1,225 | 1,524 | 6,569 | 1,351 | 471 MB | 0 |
| `check_structured` | 944 s | 157,604 | 167 | 5,017 | 25,201 | 2,981 | not recorded | 1 (P0, below) |
| `wasm_api` | 661 s | 225,300 | 340 | 10,094 | 32,451 | 2,506 | 488 MB | 0 |

The parser and WASM runs used `-jobs=1 -workers=1`. `check_structured`
stops at the first crash in that mode, and it found the P0 below after
89 s, so its long run used
`-fork=1 -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1` (one child
at a time, the same load) to keep searching past it: 944 s, one crash
input between 281 s and 310 s (the same P0), no timeout, no
out-of-memory report. The fork mode
does not report peak RSS; the `-jobs=1` runs of this target stayed under
40 MB without ASan.

What the comparison did over the final `check_structured` corpus (4,133
inputs; `tally` replay, natively 22.6 s, slowest input 3.2 s): the checker
ruled out 15,555 (input, model) pairs; the oracle also ruled out 12,500
(80.4%), could not decide 533 within its bound, and 2,478 were not
compared because the history exceeds `oracle_sized`; 44
read-uncommitted verdicts were skipped as the documented limitation, and
for every skipped one checked (`tally` prints them) the oracle answers
`Inconsistent`, as argued above. No violation in the corpus: the crash
inputs are not in it.

Gate: `scripts/gate/fuzz.sh smoke` on the same host passed in 409 s
(builds cached): `history_jsonl` 93,013 runs, `elle_edn` 165,613,
`elle_json` 212,639, `check_structured` 5,322, `wasm_api` 45,404, each in
61 to 63 s, peak RSS 34 to 491 MB. That run did not reach the P0 below.
With the P0 input placed in the working corpus, `FUZZ_TARGETS=check_structured
scripts/gate/fuzz.sh long 5` fails with exit status 1 and names the target.

### oracle_diff (2026-12-15)

`FUZZ_TARGETS=oracle_diff scripts/gate/fuzz.sh long 1260`, without
AddressSanitizer, `-jobs=1 -workers=1`, load average about 20: 1,261 s,
682,691 executions (541 per second), `cov` 4,813, `ft` 21,805, corpus
3,254 inputs (280 KB), peak RSS 191 MB, no crash, timeout or
out-of-memory report. The run's binary was built from the checker with
ADR 0015 and ADR 0016.

## Crashes found

### P0: checker false positive at read-uncommitted (fixed 2026-12-15)

Found by `check_structured`, reported to the checker workstream, not
fixed here (anomaly-core is outside this workstream). Minimised with the
`minimise` replay (greedy removal of transactions and micro-operations
while the violation stays):

```
{"v":1,"workload":"c","tables":["t0","t1"],"indexed":[],"target":"fuzz","seed":0}
{"index":0,"process":1,"session":1,"type":"invoke","time":0,"txn":[{"f":"ups","tbl":0,"id":3,"tok":2,"attr":3,"wbit":3,"grp":1,"out":null},{"f":"ins","tbl":0,"id":1,"tok":4,"attr":3,"wbit":1,"grp":1}]}
{"index":1,"process":2,"session":0,"type":"invoke","time":20,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":null},{"f":"r","tbl":0,"id":3,"lock":true,"out":null}]}
{"index":2,"process":2,"session":0,"type":"ok","time":35,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":[8]},{"f":"r","tbl":0,"id":3,"lock":true,"out":[2]}]}
```

T1 never completes: it upserts row 3 (token 2), then inserts row 1
(token 4). T2 upserts row 1 and gets `[8]`, reads row 3 as `[2]`, and
commits. A legal read-uncommitted schedule: T1's upsert is applied, T2
inserts row 1 and dirty-reads row 3, T2 commits, T1's insert fails on
the duplicate key and T1 aborts. The oracle (default limits) finds it:
`Consistent` at read-uncommitted, `Inconsistent` at every stronger model
(T2's read of T1's write is G1a there). The checker reports
`lifecycle-violation`, which every model forbids: "Row 1 of table 0: the
trace does not start with insert token 4 (trace [8])". The rule is in
`crates/anomaly-core/src/versions.rs`, `lifecycle`: with one insert on
the row from an included transaction, a chain that does not start with
its token is a lifecycle violation unless trimming dirty tokens fixes
it; it does not allow that the insert itself, of a transaction that did
not commit, was never applied. The second crash input minimises to the
same shape with an `info` outcome
(`fuzz/regressions/p0-info-insert-lifecycle.jsonl`).

Fixed in anomaly-core (`versions.rs`, commit "Do not assume an
uncommitted insert applied"): an insert by a transaction that did not
commit and whose token is absent from the trace may have failed on the
existing row; the read of that transaction's other write is G1a.
Pinned in `fuzz/tests/known_violations.rs` (checker and oracle verdicts at
every model) and `crates/anomaly-core/tests/fuzz_regressions.rs`. An
11-minute `check_structured` run on the fixed checker (20,298 runs) found
no violation.

### Harness timeouts

libFuzzer `-timeout=30` reports, fixed in the harness, not in a crate:

1. With 200,000 oracle completions per model, a 12-transaction history
   with many unknown upserts took 32 s instrumented (natively 5.0 s: 2.9 s
   for the oracle at read-uncommitted, 0.1 to 0.7 s for each other model,
   0.1 ms for the checker). Fixed by the shared 4,000-completion budget.
2. AddressSanitizer made `check_structured` about ten times slower (one
   input: 18.4 s with ASan, 1.9 s without). The checker, the oracle and
   the generator are safe Rust, so the gate builds this target with
   `--sanitizer none` in its own target directory (`fuzz/target/nosan`);
   the parser and WASM targets keep ASan.
3. With the shared budget, an 11-transaction history with 14 writes to
   one row and 4 failed writers still took 44 s instrumented. Natively the
   oracle at read-uncommitted took 266 s with 4,000 completions and
   answered `TooLarge`; every other model took 1.4 to 1.9 s. Fixed by the
   `oracle_sized` check; the input is pinned in
   `fuzz/regressions/oracle-slow-read-uncommitted.jsonl` with a unit test.

### Oracle running time (fixed 2026-12-15)

Fixed in anomaly-oracle-brute: every unit of search work now counts
against the budget (`docs/theory/ENUMERATION.md`, "Work budget"). The
original report follows.

`OracleLimits::max_completions` does not bound the oracle's running time.
In `anomaly-oracle-brute`, `search::search` loops over every commit
assignment of the unknown transactions (up to 2^30) and `row_chains`
recomputes every row's chains for each one; `chain::Grow::grow` explores
every ordered selection of a row's unobserved writes and ticks the budget
only for valid chains, so invalid permutations cost time without
consuming budget. At read-uncommitted the pool includes the writes of
transactions that did not commit. The history in
`fuzz/regressions/oracle-slow-read-uncommitted.jsonl` shows it: 266 s and
`TooLarge` at read-uncommitted with `max_completions` 4,000. This is a
running-time issue, not a soundness one: a `TooLarge` answer is never
counted as evidence.

## Not covered

- Inputs larger than libFuzzer's `max_len` (8,015 bytes for the seeded
  parser targets, 521 for `check_structured`): the limits for large inputs
  (`max_bytes`, `max_line`, `max_ops`) are covered by unit tests only.
- `oracle_diff` stays within 4 transactions and 3 rows of one table;
  wider shapes are left to `check_structured`.
- `check_structured` compares only histories within its bounds and only
  where the oracle decides within 4,000 completions; it does not exercise
  the checker's wall-clock budget (`budget_ms`) or `Unknown` verdicts
  against the oracle.
- `wasm_api` calls the Rust functions natively, not the `wasm32` build
  through `wasm-bindgen`.
