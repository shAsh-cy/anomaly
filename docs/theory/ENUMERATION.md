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
found consistent, inconsistent and too large. Measured on 2026-12-14 on the
6-CPU host in `docs/STATUS.md` while other builds were running, so wall
times are an upper bound; `user` is the CPU time reported by the shell's
`time`.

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
| `tiny` | 17,685 | 2.36 s | 0.57 s |
| `small` | 395,222 | 24.93 s | 7.87 s |
| `deletes` | 2,362 | 0.35 s | 0.08 s |
| `wide` | 985,085 | 149.93 s | 45.8 s |
| `random 10000` | 10,000 | 0.66 s | 0.36 s |

No history hit the oracle's limits (`too-large` 0 everywhere). Verdicts,
consistent / inconsistent:

| Model | `tiny` | `small` | `deletes` | `wide` | `random 10000` |
| --- | --- | --- | --- | --- | --- |
| read-uncommitted | 3,217 / 14,468 | 164,112 / 231,110 | 1,632 / 730 | 59,012 / 926,073 | 9,026 / 974 |
| read-committed | 2,917 / 14,768 | 159,018 / 236,204 | 1,608 / 754 | 48,962 / 936,123 | 9,019 / 981 |
| repeatable-read | 1,868 / 15,817 | 154,662 / 240,560 | 1,608 / 754 | 18,184 / 966,901 | 8,997 / 1,003 |
| snapshot-isolation | 1,832 / 15,853 | 150,870 / 244,352 | 1,428 / 934 | 17,131 / 967,954 | 8,990 / 1,010 |
| serializable | 1,832 / 15,853 | 150,678 / 244,544 | 1,428 / 934 | 17,131 / 967,954 | 8,989 / 1,011 |
| strong-session-snapshot-isolation | 1,832 / 15,853 | 150,870 / 244,352 | 1,428 / 934 | 17,131 / 967,954 | 8,968 / 1,032 |
| strong-session-serializable | 1,832 / 15,853 | 150,678 / 244,544 | 1,428 / 934 | 17,131 / 967,954 | 8,968 / 1,032 |
| strict-serializable | 1,367 / 16,318 | 142,182 / 253,040 | 1,143 / 1,219 | 7,515 / 977,570 | 8,960 / 1,040 |

## Soundness gate against `anomaly-core`

```text
cargo test --release -p anomaly-oracle-brute --test soundness_gate -- --ignored --nocapture
```

runs `gate_tiny`, `gate_deletes`, `gate_small`, `gate_wide` and
`gate_random` (seeds 0 to 19,999). Against `main` at 2c99e4d: no violation
on `tiny`, `deletes` and `wide`; violations on `small` and on random
histories, analysed in `SOUNDNESS.md`. `gate_small` and `gate_wide` took
229 s together (wall; 101 s `user`). Completeness (checker also
inconsistent, over all models; every enumerated history is family C):
`tiny` 893 per mille, `deletes` 996, `small` 870, `wide` 975.

## Suggested gate wiring

`make check` (bounded): `tiny` and `deletes`, a few seconds. `make full`
(wide): add `small`, `wide` and random histories. The gate scripts are not
owned by this workstream; the commands above are what they should run.
