# What I got wrong

Every wrong prediction and every rule that had to change, with dates and
commits. Started by the first build.

## 2026-12-14

- **SPEC H4-lo is vacuous for rows a predicate read did not return.**
  `absent` never satisfies a predicate, so it is always the earliest
  candidate and `lo` is always `absent`. H4-lo only yields edges for
  aggregate members (H6). Found while implementing the checker
  (commit 61b9071).
- **SPEC H4-hi as written is unsound when an unobserved version may be a
  candidate**: if R did not return row x and the unobserved tombstone (or
  an unobserved write with unknown or non-matching `attr`) lies after `hi`,
  R may have read it, and `R rw writer(succ(hi))` inside the observed chain
  is false. The checker skips the edge in that case (commit 61b9071).
- **An unobserved write is not always a version.** An `ap` to a row that
  does not exist yet commits and changes nothing; treating its token as the
  next version invents an edge. Only writes that certainly took effect
  count (commit 61b9071).
- **Turning the first Elle append into an insert is unsound**: a later
  concurrent append may be ordered first by the database (commit ec33d88).
- **The first model table let repeatable-read allow item-only
  G-nonadjacent cycles**, which Adya's PL-2.99 forbids. Fixed by splitting
  the class (ADR 0009, commit 4c5ef8b).
- **Definite-bug classes are not definite at read-uncommitted.** Reads of
  versions written by transactions that abort produce sibling traces and
  aggregates that no committed version set explains. The first checker
  reported `incompatible-order` and `aggregate-mismatch` on correct
  read-uncommitted executions of the reference engine. Found by the
  reference-engine cross-check; fix pending.
- **Planted-bug predictions that the reference engine contradicts** (from
  its design notes, before measurement): P3 as implemented returns a
  committed pre-delete version with its real `attr`, so neither
  `G1a-predicate` nor `predicate-mismatch` arises; P7's stale `SUM` usually
  equals a sum some older version set produces, so `aggregate-mismatch`
  will be rare. Measured classes go in `docs/PLANTED_BUGS.md`.
- **Monotone `attr` needs one value per row.** Increasing `attr` on every
  move cannot keep it non-decreasing in version order once concurrent
  commits reorder the moves; the generators write one fixed higher value
  per row (commit 7f4ee80).
