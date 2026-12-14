# Bounded enumeration

`anomaly_oracle_brute::Enumerator` lists every synthetic history within a
`Bounds`, without the reference engine, so the soundness gate can run
before `anomaly-refdb` exists. It uses no randomness: the order is fixed by
the bounds. What a run over these histories does and does not prove is in
`SOUNDNESS.md`, last section.

## Shape of an enumerated history

- Table 0 only, rows `1..=rows`. Row `r` has weight exponent `wbit = r`
  and `grp = 0`.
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
| `small` | 2 | 2 | 2 | r, mv, ins, pr, count | 0, 1 | `attr >= 1` | ok, info | no | yes | 2 |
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
`OracleLimits::default()` (2,000,000 completions, 12 transactions) and
prints the number of histories, the wall time, and per model the number
found consistent, inconsistent and too large. Measured on 2026-12-14, with
the ADR 0010 semantics, on the 6-CPU host in `docs/STATUS.md` while other
builds were running (load average about 30), so wall times are an upper
bound; `user` is the CPU time reported by the shell's `time`.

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
| `tiny` | 17,685 | 2.52 s | 0.64 s |
| `small` | 395,222 | 20.85 s | 10.72 s |
| `deletes` | 2,362 | 0.90 s | 0.11 s |
| `wide` | 985,085 | 200.24 s | 61.3 s |
| `random 10000` | 10,000 | 0.98 s | 0.52 s |

No history hit the oracle's limits (`too-large` 0 everywhere). Verdicts,
consistent / inconsistent:

| Model | `tiny` | `small` | `deletes` | `wide` | `random 10000` |
| --- | --- | --- | --- | --- | --- |
| read-uncommitted | 3,217 / 14,468 | 164,112 / 231,110 | 1,632 / 730 | 59,012 / 926,073 | 9,025 / 975 |
| read-committed | 2,865 / 14,820 | 158,874 / 236,348 | 1,608 / 754 | 48,962 / 936,123 | 9,019 / 981 |
| repeatable-read | 1,816 / 15,869 | 154,518 / 240,704 | 1,608 / 754 | 18,184 / 966,901 | 8,997 / 1,003 |
| snapshot-isolation | 1,780 / 15,905 | 150,726 / 244,496 | 1,428 / 934 | 17,131 / 967,954 | 8,990 / 1,010 |
| serializable | 1,780 / 15,905 | 150,534 / 244,688 | 1,428 / 934 | 17,131 / 967,954 | 8,989 / 1,011 |
| strong-session-snapshot-isolation | 1,780 / 15,905 | 150,726 / 244,496 | 1,428 / 934 | 17,131 / 967,954 | 8,968 / 1,032 |
| strong-session-serializable | 1,780 / 15,905 | 150,534 / 244,688 | 1,428 / 934 | 17,131 / 967,954 | 8,968 / 1,032 |
| strict-serializable | 1,315 / 16,370 | 142,046 / 253,176 | 1,143 / 1,219 | 7,512 / 977,573 | 8,960 / 1,040 |

ADR 0010 (updates read the version they replace) moved some verdicts
from consistent to inconsistent above read-uncommitted (for example 52
`tiny` histories under read-committed, 144 `small` histories); no count
of consistent histories went up, as expected for a change that only adds
phenomena.

## Soundness gate against `anomaly-core`

```text
cargo test --release -p anomaly-oracle-brute --test soundness_gate -- --ignored --nocapture
```

runs `gate_tiny`, `gate_deletes`, `gate_small`, `gate_wide` and
`gate_random` (seeds 0 to `ANOMALY_RANDOM_COUNT - 1`, default 20,000;
`scripts/gate/enumerate.sh random` sets 1,000,000 for `make full`). Against
`main` at fe1d6da (checker before ADR 0010): no violation on `tiny`,
`deletes` and `wide`; violations on `small` (read-uncommitted only) and on
random histories, analysed in `SOUNDNESS.md`. The five gates together took
432 s wall in one run. Completeness (checker also inconsistent, over all
models; every enumerated history is family C): `tiny` 890 per mille,
`deletes` 996, `small` 870, `wide` 975.

`gate_random` with `ANOMALY_RANDOM_COUNT=1000000` took 4 min 49 s wall
and 65 s `user` (load average about 35 on the 6-CPU host), measured while
the violations above were still present; the time is dominated by the
oracle and checker, not by reporting, so it should not change much once
they are fixed. Owner to re-measure on an idle host.

## Suggested gate wiring

`make check` (bounded): `tiny` and `deletes`, a few seconds. `make full`
(wide): add `small`, `wide` and random histories. The gate scripts are not
owned by this workstream; the commands above are what they should run.
