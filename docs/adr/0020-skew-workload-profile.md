# 0020 A skew profile for families A and C

Status: accepted

## Context

The random mixes of families A and C spread predicate reads, aggregates
and writes over all rows and all `attr` values. On PostgreSQL REPEATABLE
READ they rarely produce two concurrent transactions that each read a
range the other writes, so the C2 headline (a predicate `G2` that a
checker given only the item projection cannot see) rests on few runs.
The fix iteration asks for a workload built to provoke predicate write
skew, published next to the random one, never instead of it.

## Decision

- `anomaly_workload::Profile` has two values: `Random` (the existing
  generators, byte for byte; `Generator::new` is unchanged and a test
  pins a digest of its output for every family) and `Skew`, for
  families A and C only (`Generator::with_profile`). The header records
  `profile: "skew"`; the random profile records no profile.
- Shape (`crates/anomaly-workload/src/skew.rs`): each table has two hot
  group slots (up to four with `groups`). A group is split into a low
  band, `attr` 0 to 3, and a high band, 4 to 7. A transaction picks a
  table, a slot and a direction, makes one or two reads of one band of
  that group (a predicate read and/or a `SUM` or `COUNT`), then one or
  two writes into the other band of the same group: an insert, or a
  move of an existing row of the group. Two to four micro-operations.
  Transactions of opposite directions read each other's write band, the
  classic predicate write skew; at snapshot isolation both can commit
  and form a `G2` cycle of predicate anti-dependencies.
- Family A keeps the conditions under which the checker is exact:
  predicates are only `attr >= a` with `grp = g`, and every move of a
  row sets the single `attr1` drawn at its insert, above the insert
  value. Its directions are therefore "read the high band (`attr >= 4`),
  insert into the low band" and "read the whole group (`attr >= 0`),
  insert into the high band or move a low row up". Family C reads one
  band with `BETWEEN` and moves any row of the group to any value of
  the other band.
- The 63-row limit of ADR 0013: a slot moves to a fresh `grp` label
  (slot k uses labels k, k + n, k + 2n, ...) before a transaction whose
  inserts could exceed 63 weights, and the move happens before the
  transaction's reads are drawn, so a transaction reads and writes one
  label and both bands move together.
- `anomaly run --profile skew` (or workload `a-skew`, `c-skew`) runs it;
  `anomaly experiment c2` runs both profiles, the skew profile with
  `--skew-processes` sessions (default 12; the profile is meant for 8 to
  16), and keeps the profiles apart in its results.

## Consequences

The skew profile is a targeted workload: its detection rates measure
how often PostgreSQL lets designed write skew through, not how often a
random workload meets it, and every publication shows both profiles
side by side. Serialization failures on PostgreSQL are recorded as
`fail` like any other transaction. The checker is not changed for it.
