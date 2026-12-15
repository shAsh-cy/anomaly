# 0015 Aggregate sums decode only over clean groups

Status: accepted

## Context

ADR 0013 makes weights distinct powers of two within one `(table, grp)`
and has the checker decode a `SUM(w)` as a `u64` bit set over the rows of
the aggregate's group. The reader enforces `wbit <= 62` and `grp` on
aggregates, but it cannot check that weights are distinct: that depends
on every create of the group. Before this change the checker kept one
weight map per table, marked a `wbit` shared by two rows as unknown, and
gave up only when a set bit named such a shared weight. Two matching rows
of one group with `wbit = 5` sum to `2^6`, a bit no row owns; the checker
then reported `aggregate-mismatch` under every model, while the
brute-force oracle, which adds weights with carries, finds the history
consistent. No generator wrote duplicate weights, so no gate saw it, but
a history from any other source could.

## Decision

- The checker collects `(grp, wbit)` from every create write (`ins`, and
  `ups`, which may insert) of every transaction, whatever its outcome.
  A group is clean when each row created in it has one `(grp, wbit)`,
  every `wbit` is at most 62, and no two rows share a `wbit`
  (`crates/anomaly-core/src/weights.rs`).
- A `SUM` over a clean group is decoded exactly: a value that is not a
  non-negative integer below 2^63, or with a bit no row of the group
  owns, is `aggregate-mismatch`; a bit of a row that cannot match is
  `aggregate-mismatch`, or `G1a-predicate` when only writes of failed or
  `info` transactions could make it match (SPEC 4.1); every other set
  bit names a member. A `SUM` over a group that is not clean, or over an
  aggregate without `grp`, gives no finding and no edge.
- A `COUNT` that is not a non-negative integer is `aggregate-mismatch`:
  the oracle explains no such value.
- `internal-predicate` compares a sum's bit set with a predicate read's
  rows only over a clean group.

## Consequences

Sound on the shape above (`shared_weights_in_a_group_decode_nothing` in
`crates/anomaly-oracle-brute/tests/weights.rs`, checked against the
oracle), and on every gate set: 0 violations. Rows of different groups
sharing a `wbit` are no longer a collision, so sums over multi-group
histories, which format 2 makes the normal case, are decoded where the
table-wide map gave up. Histories with a group that is not clean lose
their sum inference; no generator writes one.
