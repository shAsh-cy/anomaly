# Soundness review of 2026-12-15

A reviewer who had not worked on the checker tried to make `anomaly-core`
report a finding on a history that some completion explains. The review
ran against `main` at 4bd100a with the brute-force oracle
(`cargo run --release -p anomaly-oracle-brute --example judge -- <file>`).
This page keeps the reviewer's table, with a column for what happened to
each row. The "Now" column is the same command on the branch that
carries ADR 0015 and ADR 0016.

Verdict strings list the eight models in this order: read-uncommitted,
read-committed, repeatable-read, snapshot-isolation, serializable,
strong-session snapshot isolation, strong-session serializable,
strict-serializable. `i` is inconsistent, `c` consistent. Checker first,
oracle second.

## Table

| # | Rule | Attempt | At 4bd100a | Reviewer's result | Now | Resolution |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `internal`: a foreign delete between an own create and an own read | own insert, foreign delete, own read `[]`; same with own upsert | iiiiiiii / iiiiiiii | holds | iiiiiiii / iiiiiiii | none needed |
| 2 | `internal`: foreign tokens between or after own tokens (ADR 0012) | own insert, foreign append, own read `[1,2]` | cccccccc / iiiiiiii | holds (completeness) | cccccccc / iiiiiiii | completeness loss of ADR 0012, measured in `COMPLETENESS.md`; SPEC wording proposed to the lead |
| 3 | `internal`: only a foreign `mv` changes `attr` | insert attr 5, updating `ups` attr 0, `pr` returns attr 5 | cccccccc / cccccccc | holds | cccccccc / cccccccc | none needed |
| 4 | `predicate-mismatch`: group of a dirty version | failed insert in group 1 read by `pr(grp = 1)`, committed insert in group 0 | iiiiiiii / iiiiiiii | false positive at read-uncommitted the oracle cannot show (shape c1b) | ciiiiiii / iiiiiiii | fixed, ADR 0016: the group is that of the version's creator; `review-dirty-insert-of-another-group.jsonl` |
| 5 | ids never reused (A2) | insert, delete, insert again | iiiiiiii / iiiiiiii | holds under A2 | iiiiiiii / iiiiiiii | none needed |
| 6 | last write in program order took effect | `ap` then `mv` with a foreign delete between | ciiiiiii / ciiiiiii | holds | ciiiiiii / ciiiiiii | none needed |
| 7 | only the first write per transaction and row reads | `p0-upsert-chain-read-uncommitted.jsonl` | ciiiiiii / ciiiiiii | holds | unchanged | none needed |
| 8 | observed `info` writer committed (H8) | `ok` and `info` append to two rows in opposite orders | ciiiiiii / ciiiiiii | holds | ciiiiiii / ciiiiiii | none needed |
| 9 | H4 anti-dependency conditions | unobserved updating `ups`; `info` delete | cccccccc / ccciiiii; cccccccc / cccccccc | holds (completeness) | same | none needed |
| 10 | locking predicate read (H7) | `pr(lock)` newer than an item read | cciiiiii / cciiiiii | holds | cciiiiii / cciiiiii | none needed |
| 11 | SUM: weights keyed by table, not group | `info` creates row 1 (group 0) and row 2 (group 1), both `wbit` 0; `SUM(grp = 1)` = 1; row 2's weight later unknown | iiiiiiii / cccccccc | violation | cccccccc / cccccccc | fixed by ADR 0015 (weights per `(table, grp)`, clean groups only); `review-sum-bit-of-another-group.jsonl`; A11b also cccccccc / cccccccc |
| 12 | SUM: dirty bit pinned to another group's row | committed row 1 (group 0, `wbit` 0), failed insert of row 2 (group 1, `wbit` 0), `SUM(grp = 1)` = 1 | iiiiiiii / ciiiiiii | violation at read-uncommitted | ciiiiiii / ciiiiiii, class `G1a-predicate` | fixed by ADR 0015; `review-sum-dirty-insert-of-another-group.jsonl`; control A12b (`info`) cccccccc / cccccccc |
| 13 | SUM: shared weight carries into another bit | two rows of group 0 with `wbit` 0, `SUM` = 2 | iiiiiiii / cccccccc | violation | cccccccc / cccccccc | fixed by ADR 0015 (a group with a shared weight is not clean); `review-sum-shared-weight-carry.jsonl` |
| 14 | `internal-predicate`: popcount of a SUM as row count | three rows of group 0 with `wbit` 0, `pr` returns all, `SUM` = 3 | ccciiiii / cccccccc | violation | cccccccc / cccccccc | fixed by ADR 0015 (sums compared only over clean groups); `review-sum-popcount-with-shared-weights.jsonl` |
| 15 | SUM: a `wbit` used in two groups | row 1 (group 0) and row 2 (group 1) both `wbit` 0; a sum of 1 in each group | cccccccc / cccccccc | holds, completeness loss | cccccccc / cccccccc | ADR 0015 decodes each group separately, so these sums now give edges and mismatch checks |
| 16 | SUM values of 2^63 and above | `SUM` = 2^62 | cccccccc / cccccccc | holds, completeness (2^63 and above accepted) | cccccccc / cccccccc | ADR 0015: a sum of 2^63 or more is `aggregate-mismatch`; test `sums_that_are_not_small_integers_are_aggregate_mismatch` |
| 17 | aggregates after own writes; writes to another table | SUM before and after own `mv`; COUNT, write to table 1, `pr` on table 0 | cccccccc / cccccccc (both) | holds | same | none needed |
| 18 | COUNT relevance over the H3 set | COUNT 1 while an unobserved move makes another row match | cccccccc / cccccccc | holds | same | none needed |
| 19 | membership edge needs the writer's final write | row 1 `[1,3,6,5]` | ciiiiiii / ciiiiiii | holds | same | none needed |
| 20 | failed `ins`, inserting and updating `ups` | three variants | cccccccc / cccccccc (all) | holds | same | none needed |
| 21 | read after own delete | append, delete, `r` and `pr` give `[]` | cccccccc / cccccccc | holds | same | none needed |
| 22 | order edges (ADR 0011) | one process on two sessions; overlapping transactions on one session; `info` writer then stale read | ccccccci / ccccccci; cccccccc / cccccccc; cccccccc / cccccccc | holds | same | none needed |
| 23 | `trim`: only trailing failed or `info` tokens are dirty | no attempt (shape c1b) | | not testable with the oracle | | open: the oracle has no rolled back versions (`SOUNDNESS.md`, c1b) |
| 24 | whole pipeline, simulated executions | 8,000 histories, 4 rows in 2 groups, ADR 0013 weights; 1,200 more with random weights | | 0 violations with generator weights; 6 with random weights, all row 13's cause | | row 13 fixed; the reviewer's simulator is not committed, so this row is not rerun |

The reviewer's histories are in the review report the lead holds; the
ones behind a fix are committed under `fuzz/regressions/review-*.jsonl`
and tested in `fuzz/tests/known_violations.rs` (rows 11 to 14 and 4) and
`crates/anomaly-core/tests/fuzz_regressions.rs` (row 4).

## Why the gates missed rows 11 to 14 and 4

Every exhaustive and random set gives each row one fixed weight and, until
format 2, one group, so no set had two rows sharing a weight within a
group (rows 13, 14), a weight reused across groups with a failed creator
(rows 11, 12), or one id created in two groups (row 4). The syntactic set
(`ENUMERATION.md`) keeps one group and distinct weights too; the
`oracle_diff` sampler (`docs/FUZZING.md`) draws rows in two groups and
gives two rows of one group the same weight in one draw out of 16, which
covers the shapes of rows 11 to 14. Row 4 needs a rolled back version the
oracle does not model.
