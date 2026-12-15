# 0021 The reference engine can run read-uncommitted with dirty writes

Status: accepted

## Context

Both soundness bugs that fuzzing found (`docs/FUZZING.md`, ADR 0012)
were read-uncommitted shapes in which a write lands on a version whose
writer has not committed: an upsert chain interleaved with another
transaction's write, and an insert of a transaction that later aborts.
The reference engine never produced either. Its read-uncommitted level
reads dirty versions but takes long write locks (PL-1), so a write
waits for the row's writer to finish, and `explore` never tried a
client rollback. The checker's cross-check against the engine
(`crates/anomaly-core/tests/refdb_crosscheck.rs`) could therefore not
have caught them.

## Decision

- `EngineConfig::dirty_writes` (off by default, used only at
  `Level::ReadUncommitted`): no lock is taken, a write applies to the
  latest version present whoever wrote it and whether or not that
  writer committed, an insert conflicts with any live latest version,
  and an upsert checks the latest version. A write whose base writer is
  already reachable from the writer over write-write dependencies would
  close a `G0` cycle; it aborts with `serialization-failure`. Removing
  an aborted transaction's versions joins its neighbours, which keeps
  the dependency graph acyclic, so committed transactions never form
  `G0`, the only cycle the read-uncommitted model forbids. When the
  writer under a dirty write rolls back, the version on top keeps the
  rolled-back token in its trace, the shape the oracle cannot judge
  (`docs/theory/SOUNDNESS.md`). The history target is `refdb-ru-dirty`.
- `explore_with(config, programs, ExploreOptions { client_aborts: true },
  visit)` also tries a client rollback at every commit step. `explore`
  is unchanged.
- `crates/anomaly-refdb/tests/dirty_writes.rs` asserts that exploration
  reaches dirty writes with all four outcomes (each of the two writers
  commits or rolls back), that the `G0` guard fires, that every
  execution satisfies the read-uncommitted ground-truth check, that
  the seeded scheduler with generated families A, C and D produces dirty
  writes, and that nothing changes with the option off.

## Consequences

The cross-check can include dirty-write executions by setting
`cfg.dirty_writes = true` for `Level::ReadUncommitted` (the seeded
scheduler with `abort_permille` already rolls back), and exhaustive
checks can call `explore_with` with client aborts. Default engine
behaviour and every existing history are unchanged.
