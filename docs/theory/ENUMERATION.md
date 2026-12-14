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
`scripts/gate/enumerate.sh random` sets 1,000,000 for `make full`). Against
`main` at 7e15fe3 (checker with ADR 0010, before ADR 0011): no violation on
`deletes`; repeatable-read and strong-session violations elsewhere, all
from ADR 0011 not yet in the checker (`SOUNDNESS.md`). The five gates
together took 168 s wall and 101 s `user` in one run. Completeness
(checker also inconsistent, over all models; every enumerated history is
family C): `tiny` 894 per mille, `deletes` 994, `small` 866, `wide` 972.

`gate_random` with `ANOMALY_RANDOM_COUNT=1000000` took 92 s wall and 63 s
`user` (load average about 16 on the 6-CPU host; an earlier run at load
about 35 took 289 s wall and 65 s `user`). It still reports the ADR 0011
violations above, which do not change the work done per history, so
expect about one minute of CPU once they are fixed. Owner to re-measure on
an idle host.

## Suggested gate wiring

`make check` (bounded): `tiny` and `deletes`, a few seconds. `make full`
(wide): add `small`, `wide` and random histories. The gate scripts are not
owned by this workstream; the commands above are what they should run.
