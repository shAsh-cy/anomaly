# 0013 Aggregate weights are powers of two within one group

Status: accepted

## Context

SPEC section 1 gave every row a weight `w = 2^wbit`, a distinct power of
two across a whole table, stored as `NUMERIC`, so that `SUM(w)` names the
exact set of matching rows (H6). The exponent grows with the number of
rows a table has ever held, so a sum is a decimal number with as many
digits as the table has rows, and summing it costs time linear in that
length. Over a history whose table grows with its length, aggregate cost
is quadratic: families A and C could not be benchmarked at 1,000,000
operations, and a two-hour family A soak could not be checked whole
(`docs/WHAT_I_GOT_WRONG.md`, 2026-12-14).

## Decision

- Weights are distinct powers of two within one `grp`: `wbit` is 0 to 62,
  so a group holds at most 63 rows. The generators enforce it; `w` is
  `BIGINT`, and every sum fits in a signed 64-bit integer.
- Every aggregate is conjoined with `grp = g`. A history whose aggregate
  has no `grp`, or whose insert or upsert has `wbit` above 62, is
  malformed and rejected by the reader.
- The checker decodes a `SUM` as a `u64` bit set over the rows of group
  `g`. A sum that is not a non-negative integer below 2^63, or that has a
  bit set for a row that could not match (or for no row of the group), is
  `aggregate-mismatch`, with the existing exceptions for broken version
  orders and writes of transactions that may have aborted (SPEC 4.1).
- Rows in the same table and group sharing a `wbit` (a generator bug or a
  hostile history) are treated as unknown weights, which widens the bound
  and never adds a finding.
- The history format version becomes 2. The reader accepts only version
  2: all committed evidence is regenerated, and the committed regression
  and fixture histories are rewritten (header version, `grp` on
  aggregates, `wbit` in range), each checked to keep its verdict.

## Consequences

Aggregate cost per read is bounded by a group's 63 rows instead of the
table's history, so predicate checking of families A and C is linear in
the history and can be measured at 1,000,000 operations. Workloads that
want more rows per table use more groups. Aggregates without `grp` can no
longer be expressed; the unconditioned form was used only to make the
decimal weights necessary in the first place. The brute-force oracle,
generators, adapter DDL and the Worker change with the checker.
