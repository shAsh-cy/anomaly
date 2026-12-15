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
  concurrent append may be ordered first by the database (commit 0472f9c).
- **The first model table let repeatable-read allow item-only
  G-nonadjacent cycles**, which Adya's PL-2.99 forbids. Fixed by splitting
  the class (ADR 0009, commit 4c5ef8b).
- **Definite-bug classes are not definite at read-uncommitted.** Reads of
  versions written by transactions that abort produce sibling traces and
  aggregates that no committed version set explains. The first checker
  reported `incompatible-order` and `aggregate-mismatch` on correct
  read-uncommitted executions of the reference engine. Found by the
  reference-engine cross-check. Fixed: such reads are G1a, G0 counts only
  cycles of committed transactions, and an aggregate that writes of
  aborted or indeterminate transactions can explain is G1a-predicate.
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
- **Order edges between overlapping transactions.** The first checker
  added session and real-time edges from a transaction to the next one in
  the session even when the first had not completed `ok` before the second
  was invoked. The brute-force gate found false G-single-session,
  G-single-predicate-session and G1c-session reports (935 of 1,000,000
  random histories under strong-session snapshot isolation). Edges now go
  only from an `ok` completion to a later invocation.
- **An update was assumed to take effect after a live read.** After a read
  saw the row, a later `ap` in the same transaction was assumed to apply,
  which produced false `internal` reports when the row had in fact been
  absent for the write. An update now counts as applied only after the
  transaction's own earlier write of the row did.
- **Writes between another transaction's two writes.** The first checker
  ordered every written version and so reported G0 where the precise
  reading is G1b (ADR 0010); at read-uncommitted, which allows G1b, that
  was a false positive. Version orders now contain installed versions only.
- **Rows with a broken version order were left out of aggregates.** After
  a dirty read by a transaction that later aborted, the row's traces no
  longer formed one chain; the checker dropped the row from the predicate
  index and then reported a correct COUNT as `aggregate-mismatch` under
  every model. The exhaustive gate could not catch it because the oracle
  cannot model that shape either; an independent review found it.
- **Two semantic choices shared by checker and oracle (ADR 0011).** An
  empty point read was treated as an item read, which is wrong for
  lock-based repeatable read, and the strong-session models enforced
  process order. Because both sides agreed, the gate reported 0
  violations; only a review against the literature found them. The gate
  checks the checker against the oracle, not the oracle against the
  definitions.
- **The C2 headline is narrower than planned.** The plan expected
  predicate G2 at PostgreSQL REPEATABLE READ that item-level checkers
  cannot see. Measured: adya rules out serializable in 26 of 40 such runs
  from item edges alone; Anomaly adds a predicate-only detection in 5 of
  40.
- **Planted-bug predictions.** B4 and P6 are never detected at the level
  they were planted for, and P3 and P5 never fire the predicted class.
- **The item projection kept writes that did not apply.** Exported to
  adya, it produced false positives on all 13 controls; the first fix
  also dropped unobserved inserts and hid a real G2-item.
- **Quadratic inputs.** The first bench generator, and the workload's
  aggregate weights (decimal 2^wbit summed over all rows), grow faster
  than the history; family A and C were not measured at 1,000,000 ops.
- **Predicate inference was superlinear.** Measured exponents 1.70 and
  2.22 between 10,000 and 100,000 operations, against a near-linear
  design target: every predicate read scanned every row the history had
  held. Fixed with a per-table index of candidate rows and per-predicate
  caches; the exponents are now 1.06 to 1.23.
- **The soak history outgrew the host.** Family A's predicate reads
  return every live row, so a 2-hour run wrote 18.7 GB and could not be
  checked whole. `anomaly run` had also applied the untrusted-input size
  cap to its own history and refused to check it; fixed.
- **An uncommitted insert was assumed applied.** Outside the enumeration
  bounds, fuzzing against the oracle found a read-uncommitted history the
  checker called a `lifecycle-violation` under every model: the
  uncommitted insert had legally failed on a duplicate key. The gate never
  produced that shape; the fuzz target did, in 89 seconds.
- **The UI rejected a class the checker reports.** ADR 0009 added
  `G-nonadjacent-predicate` to the Rust types and the generated
  TypeScript type, but the UI's hand-written validator list was not
  updated, and TypeScript accepts a subset list silently. No scenario
  produced the class until a regenerated one did; the fresh-clone
  `make full` caught it in Playwright. Closed sets in the validator are
  now checked for exhaustiveness at compile time.
- **`internal` assumed nothing lands between own writes.** The second
  fuzzing P0: at read-uncommitted another transaction's write may sit
  between a transaction's own two writes to a row, but `internal` ruled
  out every model when a read showed it. Fixed with a measured
  completeness cost (ADR 0012).

## 2026-12-15

- **The gate sets were all executions of one model.** Every exhaustive
  preset left out `ups` or non-`ok` outcomes, and the random generator
  applies each transaction whole, one at a time, so neither fuzzing P0
  (an uncommitted insert that failed; a foreign upsert between two own
  upserts) could occur in any set. Per set and bound in
  `docs/theory/ENUMERATION.md`. The syntactic set now lists every
  well-formed history at small bounds; with both fixes reverted its
  `syn2x2` preset gives 2,988 violations.
- **Aggregate sums were decoded per table, not per group.** The soundness
  review of 2026-12-15 found four false positives from weights shared
  within a group or reused across groups (ADR 0015) and one from a dirty
  insert in another group than the committed one (ADR 0016). Every gate
  set gave each row one weight and one group, so none had these shapes.
  `docs/theory/SOUNDNESS_REVIEW.md`.
