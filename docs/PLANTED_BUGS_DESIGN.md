# Planted bugs: design notes

The reference engine (`crates/anomaly-refdb`) carries 14 mutations
(`Mutation` in `src/mutation.rs`). Each one is a named switch consulted at
exactly one hook point, a method of `Hooks` in `src/hooks.rs`; the engine
asks the hook instead of testing the mutation inline. This file states,
per mutation, the defect, the hook point, the workload families and
isolation levels that can expose it, the class we expect a black-box
checker to report, and the seed for which the white-box test shows the
anomaly in the ground truth. The generated table `docs/PLANTED_BUGS.md`
(detection results) is produced separately.

## How the demonstrations work

`crates/anomaly-refdb/tests/mutations.rs` runs one workload per mutation
through `run_with_setup` with the mutation on, and checks a white-box
condition over the ground truth (the engine's real version orders and the
exact version set of every read). The same seed without the mutation must
not show it (control). The serialization graph used there
(`tests/common/mod.rs`) is written independently of `anomaly-core`.
Unless stated, runs use `GenParams::default()`, 4 client processes and a
budget of 120 transactions.

Regenerate the seeds with:

    cargo test --release -p anomaly-refdb --test mutations -- --ignored --nocapture

Timing constants (`Knobs::default()`, in logical clock ticks, one tick per
engine action): B3 stride 3, B4 lag 6, P4 window 6, P7 lag 6.

## Mutations

### B1 Lost update

- Defect: snapshot isolation without first-committer-wins. A write that
  finds a committed version newer than its snapshot is applied to that
  latest version instead of aborting.
- Hook: `first_committer_wins` (writes and upserts, `src/writes.rs`).
- Exposed by: levels SI and SSI (the only ones using first-committer-wins);
  all families with read-then-write transactions (A, C, D, E).
- Under SSI the read-then-overwrite pattern gives `T1 -rw-> T2 -ww-> T1`,
  which makes no transaction a pivot, so SSI does not catch it either.
- Expected class: `G-single`.
- Demonstrated: SI, family D, 6 processes, seed 0: a cycle with exactly one
  anti-dependency closed by `ww`/`wr` edges.

### B2 Dirty read

- Defect: plain reads see the latest version of every row, committed or
  not.
- Hook: `read_dirty` (read view, `src/view.rs`).
- Exposed by: RC, SI, SSI with aborts (client aborts, serialization
  failures) or with transactions writing a row twice; families A to E.
- Unobservable under S2PL: a reader needs a shared lock on the row, which
  waits for the writer to finish, so no uncommitted version is ever read.
  Under RU the bug is the level's normal behaviour.
- Expected class: `G1a` (reads of aborted writes), `G1b` (intermediate
  reads).
- Demonstrated: RC, family D, `abort_permille = 200`, seed 0: committed
  reads of aborted or intermediate versions.

### B3 Fractured commit

- Defect: a commit becomes visible row by row; the k-th row written becomes
  visible `k * stride` ticks after the commit.
- Hook: `commit_visibility` (commit, `src/txn.rs`).
- Exposed by: every level that reads committed data by timestamp (RC, SI,
  SSI, and S2PL, whose current reads also respect visibility time);
  needs transactions that write two or more rows and readers that read
  them; families A to E.
- Expected class: `G-single` (a reader sees one of a transaction's writes
  but not another).
- Demonstrated: SI, family D, 6 processes, seed 0.

### B4 Stale snapshot

- Defect: snapshots are taken from a clock that lags the real one by
  `b4_lag` ticks, so a transaction can miss commits that finished before it
  started.
- Hook: `snapshot_clock` (snapshot acquisition, `src/view.rs`).
- Exposed by: RC, SI, SSI; families A to E.
- Unobservable under RU (reads are dirty, no snapshot) and S2PL (current
  reads under locks, no snapshot).
- Expected class: `G-single-realtime`.
- Demonstrated: SI, family D, 6 processes, seed 0: an anti-dependency
  `R -rw-> W` closed by a path that uses a real-time edge.

### B5 SSI blind spot

- Defect: SSI records no SIREAD marker for item reads (`r`) and draws no
  rw-antidependency from them.
- Hook: `siread_item` (`src/reads.rs`).
- Exposed by: SSI only; families with item reads (A, C, D, E).
- Expected class: `G2-item` (write skew through item reads).
- Demonstrated: SSI, family D, 6 processes, seed 0: a cycle whose
  anti-dependencies are all item anti-dependencies.

### B6 Abort leak

- Defect: when a transaction aborts, its versions are not removed; they
  become visible as of the abort, as if committed. Applies to every abort
  (client rollback, serialization failure, deadlock, unique violation).
- Hook: `abort_leaks` (abort, `src/txn.rs`).
- Exposed by: every level; families A to E with aborts.
- Expected class: `G1a`.
- Demonstrated: RC, family D, `abort_permille = 200`, seed 0.

### B7 Replica long fork

- Defect: a replica may apply any pending commit whose rows no earlier
  pending commit touches, instead of the oldest pending commit. Per-row
  order is kept, so traces stay consistent, but two replicas can apply
  independent commits in different orders.
- Hook: `replica_reorders` (`Engine::enabled`, replica apply actions).
- Exposed by: family E with at least two replicas, at any level (replica
  reads take no locks and no SIREAD markers).
- Unobservable in families A to D and in `explore` (no replica endpoints).
- Expected class: `G-nonadjacent` (long fork).
- Demonstrated: SI, family E over D, 2 replicas, 6 processes, budget 200,
  seed 156: readers `r1`, `r2` and writers `t1`, `t2` with
  `t1 -wr-> r1 -rw-> t2 -wr-> r2 -rw-> t1`. It is rare: replicas usually
  catch up before two independent commits are pending.

### P1 Missing range lock

- Defect: SSI takes no SIREAD range marker for predicate reads and
  aggregates, and draws no rw-antidependency from them.
- Hook: `siread_range` (`src/reads.rs`).
- Exposed by: SSI only; families A, B, C, E over A.
- Expected class: `G2`.
- Demonstrated: SSI, family A, seed 11: a cycle that disappears when
  predicate anti-dependencies are removed from the graph.

### P2 Snapshot leak on scan

- Defect: range scans (`pr`, `agg`) also return rows that are absent from
  the snapshot but have a committed version, that is, rows inserted after
  the snapshot.
- Hook: `scan_sees_new_rows` (`Engine::scan`).
- Exposed by: SI and SSI (transaction-wide snapshots); families with
  inserts and scans (A, C, E over A). Family B inserts only in setup, so it
  cannot expose it.
- Unobservable under RC (the statement snapshot is taken in the same atomic
  step as the scan, so no insert can commit in between), RU and S2PL (no
  snapshot to leak past).
- Expected class: `internal-predicate` when the transaction scans twice,
  otherwise `G-single-predicate`.
- Demonstrated: SI, family A, seed 0: a read observed another
  transaction's version that was not visible at the reader's snapshot.

### P3 Dead index entries

- Defect: on indexed tables, an index-range scan whose row's visible
  version is a tombstone returns the dead index entry, that is, the last
  live version before the delete.
- Hook: `index_dead_entries` (`Engine::scan`).
- Exposed by: family B (the only family with deletes), indexed tables
  only, at every level. Unindexed tables use a sequential scan and are
  unaffected.
- Expected class: the returned version is a committed one with the `attr`
  it really had, so neither `G1a-predicate` nor `predicate-mismatch` (the
  classes predicted in `mutation.rs`) arise from it. We expect
  `G-single-predicate` or `G-single-realtime` (a stale read of a row whose
  delete was visible), and `internal` when the deleting transaction itself
  scans the row afterwards.
- Demonstrated: SI, family B, seed 0: a read observed a version older than
  one visible at its snapshot.

### P4 Stale secondary index

- Defect: on indexed tables, a move (`mv`) updates the heap at once but the
  index key for `p4_window` ticks later; index scans filter on the old key
  and return the heap row with its new `attr`, without a recheck.
- Hook: `index_fix_at` (`Engine::scan`).
- Exposed by: indexed tables only, every level. In family C a returned row
  can fail the predicate. In families A and B moves are monotone, so the
  old key fails exactly where the new `attr` would match (A) or the old
  key matches where the new one does not (B): the visible symptom is then
  a missing or an extra row rather than a mismatching one.
- Expected class: `predicate-mismatch` (family C), `G-single-predicate`
  (families A and B).
- Demonstrated: SI, family C, seed 0: a predicate read returned a row
  whose `attr` is outside the predicate.

### P5 Upsert race

- Defect: the upsert's uniqueness check reads the statement snapshot
  instead of the latest version, and waits for no lock when the snapshot
  shows no row. A concurrently inserted row is then inserted again as a
  second physical row with the same id.
- Hook: `upsert_checks_snapshot` (`src/writes.rs`, `src/lockplan.rs`).
- Exposed by: every level; families with `ups` (A, C, E over A).
- Item reads return the first live physical row; predicate reads return
  both rows.
- Expected class: `duplicate-element` (two rows with one id in a predicate
  read), `incompatible-order` or `G-single` from the second row's trace.
- Demonstrated: RC, family A, seed 0: two physical rows with one id live
  at once in the ground truth.

### P6 Weak locking read

- Defect: `FOR UPDATE` reads the plain snapshot and takes no lock.
- Hook: `weak_locking_read` (`src/reads.rs`, `src/lockplan.rs`).
- Exposed by: RC and RU (lost update through a locking read), SI (write
  skew that locking reads would have turned into a conflict); family A
  (the only family with locking reads) and E over A.
- Unobservable under S2PL and SSI: a weak locking read is still a plain
  read, which takes a shared lock (S2PL) or an SIREAD marker (SSI), so the
  level stays serializable.
- Expected class: `G-single`.
- Demonstrated: RC, family A, 6 processes, budget 300, seed 0: a locking
  item read whose overwriter reaches the reader through `ww`/`wr` edges.

### P7 Aggregate drift

- Defect: on indexed tables, `SUM` reads an index that lags the snapshot by
  `p7_lag` ticks and does not hold the transaction's own entries.
- Hook: `stale_sum_lag` (`Engine::read_agg`).
- Exposed by: family A (the only family with aggregates) and E over A,
  indexed tables, every level. `COUNT` is unaffected.
- Expected class: `internal-predicate` when the transaction also reads the
  same predicate; otherwise the stale sum is usually a sum some older
  version set produces, so `aggregate-mismatch` will be rare and
  `G-single-predicate` or `G-single-realtime` more likely.
- Demonstrated: SI, family A, seed 0: an aggregate observed a version older
  than one visible at its snapshot.

## Engine behaviour the mutations rely on

- Levels are `IsolationImpl` policies (`src/level.rs`): RU reads dirty;
  RC reads a fresh snapshot per statement and writes the latest committed
  version after waiting for the row lock; SI and SSI read one snapshot per
  transaction, fixed at the first statement, with first-committer-wins;
  SSI adds Cahill's conservative pivot rule over SIREAD row markers and
  range markers (a predicate on indexed tables, the whole table otherwise);
  S2PL takes shared row and range locks, exclusive row locks, blocks, and
  resolves deadlocks by aborting a transaction on the waits-for cycle.
- Every level takes exclusive row locks for writes and locking reads.
- Replica transactions are read-only and see a prefix of their replica's
  apply order. SSI does not make replica reads serializable (as in
  PostgreSQL, where standbys do not offer SERIALIZABLE).
