# 0016 A predicate read's group check uses the creator of the version read

Status: accepted

## Context

`predicate-mismatch` reports a row a predicate read returned although the
returned version cannot satisfy the predicate. For a predicate with
`grp`, the checker compared it with the group of the row's committed
creator (the first write of the row's chain, else the one group all
non-failed creates agree on). A version read may be the dirty version of
an insert whose transaction failed, and that insert may name another
group than the later committed one. The soundness review of 2026-12-15
(`docs/theory/SOUNDNESS_REVIEW.md`, row 4) gave such a history: a failed
insert creates row 1 in group 1, a `pr(grp = 1)` returns that version,
and a committed insert later creates row 1 in group 0. The read is a
dirty read: legal at read-uncommitted, `G1a-predicate` above. The checker
also reported `predicate-mismatch`, which every model forbids. Only
histories that create one id in two groups reach it; the workload
generator never does.

## Decision

The group of a returned version is the group of the write that created
it: the writer of the trace's first token, when that writer is an `ins`
or `ups`. When the first token has no such writer, the group check is
skipped (the trace is then malformed and other rules report it). The
range check on `attr` is unchanged.

## Consequences

The review history is consistent at read-uncommitted and `G1a-predicate`
above (`dirty_insert_is_matched_by_its_own_group` in
`fuzz/tests/known_violations.rs` and in
`crates/anomaly-core/tests/fuzz_regressions.rs`). The oracle cannot
check this history at read-uncommitted (one chain per row, no rolled back
versions; `SOUNDNESS.md`, shape c1b), so the test pins the checker's
verdicts only. For a history whose creates of a row agree on the group,
which includes every generated history, the check is the one before.
