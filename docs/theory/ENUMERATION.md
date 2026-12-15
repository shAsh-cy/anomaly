# Bounded enumeration

`anomaly_oracle_brute::Enumerator` lists every synthetic history within a
`Bounds`, without the reference engine, so the soundness gate does not
depend on `anomaly-refdb`. It uses no randomness: the order is fixed by
the bounds. What a run over these histories does and does not prove is in
`SOUNDNESS.md`, last section.

## Shape of an enumerated history

- Table 0 only, rows `1..=rows`. Row `r` has weight exponent `wbit = r`
  and `grp = 0`; every aggregate carries `grp = 0` (history format 2,
  ADR 0013).
- With `setup`, process 0 first runs an `ok` transaction inserting every
  row with `attr = attrs[0]` and token `r`, and completes before anything
  else is invoked.
- Then `txns` transactions on processes 1, 2, ... (session = process). Each
  is a sequence of 1 to `max_mops` letters from the alphabet: item read,
  append, move to each value in `attrs`, insert with each value in `attrs`,
  delete, upsert with each value in `attrs` (one letter per row), and
  predicate read, `COUNT` and `SUM` (one letter per predicate in `preds`),
  restricted to `ops`. Each transaction has an outcome from `outcomes`
  (`Invoke` means no completion). Write tokens are numbered in order.
- Layout: all transactions invoked, then all completed (no real-time order
  among them). Transactions are then interchangeable, so only multisets of
  (shape, outcome) are listed. With `serial`, every sequence is also listed
  one transaction after another.
- Results, for `ok` transactions only (`fail` and `info` record none): item
  reads return `[]` or any duplicate-free sequence of the row's non-delete
  tokens that starts with an inserting token, up to `max_trace` long;
  upserts return such a sequence ending in their own token; predicate reads
  return, per row, nothing or one such trace with any `attr` in `attrs`;
  `COUNT` returns 0 to `rows`; `SUM` returns the sum of `2^r` over any
  subset of rows.

So most enumerated histories are not realisable; they exercise the
checker's definite-bug and inference rules as much as its cycle search.

## Presets

| Preset | txns | rows | max_mops | ops | attrs | preds | outcomes | setup | serial | max_trace |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `tiny` | 2 | 1 | 2 | r, ap, mv, del, pr | 0, 1 | `attr >= 1` | ok | yes | no | 3 |
| `small` | 2 | 2 | 2 | r, mv, ins, pr, count | 0, 1 | `attr >= 1 and grp = 0` | ok, info | no | yes | 2 |
| `deletes` | 2 | 2 | 1 | r, del, mv, pr | 0, 1 | `attr <= 0` | ok, info, fail | yes | yes | 2 |
| `wide` | 3 | 1 | 2 | r, ap, mv, pr | 0, 1 | `attr >= 1` | ok | yes | no | 2 |

## Measurements

Command, for each preset:

```text
cargo build --release -p anomaly-oracle-brute --example enumerate --locked
./target/release/examples/enumerate <preset>
./target/release/examples/enumerate random 10000
```

The example decides every history against all eight models with
`OracleLimits::default()` (2,000,000 units of search work, 12
transactions) and prints the number of histories, the wall time, and per model the number
found consistent, inconsistent and too large. Measured on 2026-12-14, with
the ADR 0010 and ADR 0011 semantics, on the 6-CPU host in `docs/STATUS.md`
while other builds were running (load average about 16), so wall times are
an upper bound; `user` is the CPU time reported by the shell's `time`.

Counting only (`./target/release/examples/enumerate <preset> count`):

| Preset | Histories |
| --- | --- |
| `tiny` | 17,685 |
| `small` | 395,222 |
| `deletes` | 2,362 |
| `wide` | 985,085 |

Oracle on every history and all eight models (one run each):

| Set | Histories | Wall time | `user` time |
| --- | --- | --- | --- |
| `tiny` | 17,685 | 0.57 s | 0.56 s |
| `small` | 395,222 | 10.72 s | 8.00 s |
| `deletes` | 2,362 | 0.07 s | 0.07 s |
| `wide` | 985,085 | 78.95 s | 48.6 s |
| `random 10000` | 10,000 | 0.64 s | 0.42 s |

No history hit the oracle's limits (`too-large` 0 everywhere). Verdicts,
consistent / inconsistent:

| Model | `tiny` | `small` | `deletes` | `wide` | `random 10000` |
| --- | --- | --- | --- | --- | --- |
| read-uncommitted | 3,217 / 14,468 | 164,112 / 231,110 | 1,632 / 730 | 59,012 / 926,073 | 9,025 / 975 |
| read-committed | 2,865 / 14,820 | 158,874 / 236,348 | 1,608 / 754 | 48,962 / 936,123 | 9,019 / 981 |
| repeatable-read | 2,056 / 15,629 | 157,014 / 238,208 | 1,608 / 754 | 24,716 / 960,369 | 9,012 / 988 |
| snapshot-isolation | 1,780 / 15,905 | 150,726 / 244,496 | 1,428 / 934 | 17,131 / 967,954 | 8,990 / 1,010 |
| serializable | 1,780 / 15,905 | 150,534 / 244,688 | 1,428 / 934 | 17,131 / 967,954 | 8,989 / 1,011 |
| strong-session-snapshot-isolation | 1,780 / 15,905 | 150,726 / 244,496 | 1,428 / 934 | 17,131 / 967,954 | 8,970 / 1,030 |
| strong-session-serializable | 1,780 / 15,905 | 150,534 / 244,688 | 1,428 / 934 | 17,131 / 967,954 | 8,970 / 1,030 |
| strict-serializable | 1,315 / 16,370 | 142,046 / 253,176 | 1,143 / 1,219 | 7,512 / 977,573 | 8,960 / 1,040 |

ADR 0010 (updates read the version they replace) moved verdicts from
consistent to inconsistent above read-uncommitted (for example 52 `tiny`
histories under read-committed, 144 `small` histories). ADR 0011 moved
verdicts the other way only where it removes constraints: repeatable-read
(empty point reads now give predicate anti-dependencies, which PL-2.99
allows: 240 more `tiny`, 2,496 more `small`, 6,532 more `wide` and 15
more random histories consistent) and the strong-session models on random
histories (process order no longer enforced: 2 more consistent). Every
other count is unchanged.

## Soundness gate against `anomaly-core`

```text
cargo test --release -p anomaly-oracle-brute --test soundness_gate -- --ignored --nocapture
```

runs `gate_tiny`, `gate_deletes`, `gate_small`, `gate_wide` and
`gate_random` (seeds 0 to `ANOMALY_RANDOM_COUNT - 1`, default 20,000;
`scripts/gate/enumerate.sh random` sets 1,000,000 for `make full`).

Current result, with ADR 0010 and ADR 0011 in both the checker and the
oracle and ADR 0012 in the checker: 0 violations at every model on every set. The committed evidence
is `evidence/enumeration/{tiny,deletes,small,wide,random}.json`, written
by `anomaly enumerate --preset <set> --json` and `anomaly enumerate
--random 1000000 --json`; each file lists, per model, the histories the
checker and the oracle find inconsistent, and per family the
completeness. The generated figures are in `README.md` and section 6.1
of `docs/paper/draft.md`.

Earlier run, kept for the record: against `main` at 7e15fe3 (checker with
ADR 0010, before ADR 0011) there was no violation on `deletes` and there
were repeatable-read and strong-session violations elsewhere, all from
ADR 0011 not yet in the checker (`SOUNDNESS.md`). Those were fixed by the
ADR 0011 checker commits (94a2656, 56756d0).

## Syntactic exhaustive set

`anomaly_oracle_brute::syntax` lists every well-formed history within
`SyntaxBounds`, not only those of one execution model: per transaction
an outcome (`ok`, `fail`, `info`, or none) and a sequence of
micro-operations of every kind (`r`, `ap`, `mv`, `ins`, `del`, `ups`,
`pr`, `COUNT`, `SUM`), every real-time order of invocations and
completions, and, with `Orders::Sessions`, every way to share processes
and sessions between transactions that run one after another. Rows are
1 and 2 of table 0, group 0, `wbit` equal to the id; `attr` is 0 or 1;
the predicate is `attr >= 1` (aggregates add `grp = 0`). Results are
listed for `ok` transactions only (the others record none): item reads
return `[]` or any trace some completion can produce, up to 3 tokens;
upserts any such trace ending in their own token; predicate reads per
row nothing or such a trace with its `attr`; `COUNT` 0 to the rows that
can match; `SUM` the weights of any subset of those rows.

Reductions, each sound for the gate (a soundness violation needs the
oracle to find the history consistent at some model):

- Renaming. Transactions are permuted and rows 1 and 2 swapped; only
  the least form of each skeleton is kept. Tokens are numbered in
  transaction then micro-operation order. `signature` renames rows,
  transactions, processes, sessions and tokens; weights are printed as
  they are, so a row swap that keeps each row's weight is a different
  history and is listed.
- Results. A result no completion can produce (a trace that does not
  start with a create, that holds a token after a delete or out of
  program order, that is too long, a predicate row whose `attr` is not
  its version's, a `COUNT` above the rows that can match) makes the
  history inconsistent at every model, so leaving it out hides nothing.
  The test `excluded_results_are_inconsistent_everywhere` checks this
  with the oracle: over the full result space on two bounds (1 row, 2
  transactions, at most 2 micro-operations each and 3 in all; 2 rows, 2
  transactions of 1 micro-operation), every history left out is
  inconsistent at all eight models.
- Reads in transactions that are not `ok` are left out: they have no
  result and constrain nothing.
- `attr` is varied only in skeletons with a predicate read or aggregate;
  without one no rule reads it.
- The `lock` flag of `r` and `pr` is not varied: neither the checker nor
  the oracle reads it (SPEC H7).

Presets and counts
(`./target/release/examples/syntax <preset> count`, one run each,
2026-12-15, load average about 30, so times are upper bounds):

| Preset | Transactions | Micro-operations each / in all | Layouts | Skeletons | Histories | Count time |
| --- | --- | --- | --- | --- | --- | --- |
| `syn2x2` | 2 | 2 / 4 | real time | 267,648 | 629,958 | 1.3 s |
| `syn2x2s` | 2 | 2 / 4 | sessions | 673,188 | 1,677,819 | 1.7 s |
| `syn3x1` | 3 | 1 / 3 | real time | 54,062 | 81,055 | 0.5 s |
| `syn3x1s` | 3 | 1 / 3 | sessions | 444,404 | 691,170 | 2.3 s |
| `syn2x3t4` | 2 | 3 / 4 | real time | 767,427 | 1,867,902 | 3.9 s |
| `syn2x3t4s` | 2 | 3 / 4 | sessions | 1,937,877 | 4,964,436 | 8.3 s |
| `syn3x2t4` | 3 | 2 / 4 | real time | 2,911,139 | 7,963,457 | 27.8 s |
| `syn2x3t5` | 2 | 3 / 5 | real time | 9,904,407 | 62,410,203 | 62.2 s |
| `syn3x2t5` | 3 | 2 / 5 | real time | not finished in 600 s | | |

Gate (`./target/release/examples/syntax <preset> gate 2`: checker on
every history, oracle on every model the checker rules out, 2 threads):

| Preset | Wall time | Violations | Checker inconsistent, read-uncommitted / strict-serializable |
| --- | --- | --- | --- |
| `syn2x2` | 18.1 s | 0 | 149,292 / 267,481 |
| `syn2x2s` | 48.8 s | 0 | 433,341 / 794,176 |
| `syn3x1s` | 33.7 s | 0 | 50,595 / 201,735 |
| `syn2x3t4` | 65.4 s | 0 | 506,505 / 806,752 |
| `syn2x3t4s` | 151.3 s | 0 | 1,436,799 / 2,362,618 |
| `syn3x2t4` | 611.1 s | 0 | 2,145,385 / 3,917,544 |

The oracle agreed on every model the checker ruled out, and returned
`TooLarge` on none. `scripts/gate/enumerate.sh bounded` runs `syn2x2s`
and `syn3x1s`, the membership test below and the excluded-results test;
`wide` runs `syn2x3t4s` and `syn3x2t4`.

Bounds not reached: the brief asked for (a) 2 transactions of up to 3
micro-operations and (b) 3 transactions of up to 2. The gate reaches
both with at most 4 micro-operations in all; (a) with 5 in all is 62.4
million histories, about 33 times `syn2x3t4`, and (b) with 5 in all did
not finish counting in 600 s (the canonical form over 3! transaction
orders and 2 row orders dominates). Neither full bound (6 in all) is in
the gate. Sessions are listed for 2 transactions and for 3 of one
micro-operation, not for `syn3x2t4`.

Power on the two fuzzing P0s: with both fixes (commits ee7db08 and
7c52656) reverted in `anomaly-core`, `syn2x2` gives 2,988 violations at
read-uncommitted and none elsewhere. The test
`syntax_set_contains_the_fuzzing_p0s` checks that each reduced P0
(`crates/anomaly-oracle-brute/tests/data/p0-*-reduced.jsonl`) keeps the
checker's and the oracle's verdicts at every model and lies in `syn2x2`
up to renaming. Reductions: one table; rows renamed to 1 and 2 with
`wbit` equal to the id and `grp` 0; `attr` 0; transactions and
micro-operations the violation does not need removed; processes and
sessions made distinct; `ok` results the fuzzer left unknown replaced
by ones a completion explains.

## Why the earlier sets missed the fuzzing P0s

P0 1, an uncommitted insert assumed applied (fixed in ee7db08). Reduced:
T1 never completes, upserts row 1 (token 1) and inserts row 2 (token 2);
T2 commits, upserts row 2 and gets `[3]`, and reads row 1 as `[1]`.
Legal at read-uncommitted: T1's upsert applies, T2 creates row 2 and
reads T1's row 1, then T1's insert fails on the duplicate key and T1
aborts. Wrong assumption: a create of a transaction that may have
committed took effect, so row 2's trace had to start with token 2
(`lifecycle-violation` at every model). The `info` variant is the same
with T1 completing `info` and creating both rows by `ins`.
- `tiny`, `wide`: one row, no `ins` or `ups`, `ok` only.
- `deletes`: one micro-operation per transaction, no `ins` or `ups`;
  the setup creates every row.
- `small`: has `ins` and `info` but not `ups` or unfinished
  transactions. With `ins` only, T2 must create row 2, read row 2 and
  read row 1: three micro-operations, above `max_mops` 2.
- `random`: each transaction applies all its writes or none
  (`applies` in `random/mod.rs`), and transactions run one at a time,
  so a read that shows T1's upsert comes with T1's insert of row 2. A
  corrupted result is drawn from traces of applied states (`seen`), the
  same set.
- Reference engine cross-check: its `info` is a commit whose
  acknowledgement was lost, so the transaction did commit; an aborted
  transaction is always `fail`, and the checker never assumes a `fail`
  write applied.

P0 2, `internal` assumed nothing lands between own writes (fixed in
7c52656, ADR 0012). Reduced: T0 upserts row 1 and gets `[2, 1]`; T2
upserts row 1 (`[2]`) and again (`[2, 1, 3]`). Legal at
read-uncommitted: T0's upsert overwrites T2's uncommitted version (a
dirty write; PL-1 proscribes only write cycles, G0). Wrong assumption: after own writes, a
read of the row ends with the own tokens. The oracle accepts a foreign
token in the version an upsert overwrites but not in an item read after
an own write (it then requires exactly the own latest version), so only
`ups` exposes this.
- `tiny`, `small`, `deletes`, `wide`: no `ups`.
- `random`: transactions run one at a time, so no token of another
  transaction lands between two writes of one transaction, and `seen`
  holds no trace with a fresh token in it.
- Reference engine cross-check: at read-uncommitted it holds write
  locks until the transaction ends (`Level::ReadUncommitted` in
  `anomaly-refdb`), so no foreign write lands between a transaction's
  own writes.

## Work budget

`OracleLimits::max_completions` counts every unit of search work: each
commit assignment of the `info` and unfinished transactions, each partial
chain visited while ordering a row's unobserved writes (valid or not),
each combination of chains, and each combination of read choices. Each
unit costs work polynomial in the history's size, so the oracle returns
`TooLarge` after a bounded amount of work. Before this, only valid chains
and read combinations counted, and fuzzing found a history
(`crates/anomaly-oracle-brute/tests/data/oracle-slow-read-uncommitted.jsonl`)
that ran 266 s at read-uncommitted with a bound of 4,000. It now returns
`TooLarge` within milliseconds at that bound under every model, and within
4 s in a release build at the default bound (`TooLarge` at
read-uncommitted, inconsistent under the other models). Test
`budget_bounds_the_run_time_of_the_fuzz_regression`. Counting more work
changed no verdict on the gate sets: with the new budget, the five gates
(random with `ANOMALY_RANDOM_COUNT=1000000`) give per model exactly the
counts in `evidence/enumeration/*.json`, with `too_large` 0 everywhere
(345 s for the five gates, load average about 27).

## Gate wiring

`scripts/gate/enumerate.sh`: `make check` runs `bounded` (`tiny`,
`deletes`, syntactic `syn2x2s` and `syn3x1s`, the P0 membership test,
the excluded-results test, and 100,000 cases of the seeded
`oracle_diff` property, `docs/FUZZING.md`); `make full` adds `wide`
(`small`, `wide`, syntactic `syn2x3t4s` and `syn3x2t4`) and `random`
(1,000,000 random histories).
