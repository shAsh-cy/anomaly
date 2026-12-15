# 0014 PostgreSQL test clusters belong to one checkout

Status: accepted

## Context

The test harness started PostgreSQL clusters under `.local-data/pg/` on
fixed ports 54329 and 54330. A fresh clone running `make full` while the
main checkout's cluster was up failed twice: the second checkout's
cluster could not bind the port, and its tests could have connected to
the other checkout's server.

## Decision

- Each cluster lives inside the checkout that uses it. Its port is
  derived from FNV-1a of the checkout's absolute path and the cluster
  name into 55000 to 59999, then the first free port from there is
  taken (`crates/anomaly-adapters/src/pg/local.rs`).
- The chosen port and data directory are written to
  `.local-data/pg/<name>.port`. A running cluster's port is read from its
  own `postmaster.pid`, never from configuration, so the harness only
  connects to the postmaster of its own data directory; after a start,
  the port in `postmaster.pid` must match.
- The harness refuses a data or socket directory outside the checkout
  (`ANOMALY_PG_DATA` must point inside it). `ANOMALY_PG_PORT` and
  `ANOMALY_PG_FAULT_PORT` are removed.
- Gate stages that start clusters stop them on exit
  (`scripts/lib/pg.sh`).

## Consequences

Two checkouts can run their gates at the same time
(`crates/anomaly-adapters/tests/pg_checkouts.rs`). A port can still be
taken between the probe and the start by an unrelated program; the start
then fails with PostgreSQL's own error and a rerun picks another port.

## Amendment: socket directories in deep checkouts

Unix socket paths are limited to 107 bytes. A checkout in a deep
directory (a worktree under `.claude/worktrees/`, a temporary clone)
pushes `<checkout>/.local-data/pg/<name>.s/.s.PGSQL.NNNNN` past it and
PostgreSQL refuses to start. When the socket path would not fit,
`local::socket_dir` places the socket in
`<tmp>/anomaly-pg-<hash of the data directory>` instead. The data
directory, the port and the lock file stay in the checkout, so ownership
is unchanged; the socket directory is still created with mode 0700, and
a directory of that name owned by another user makes the start fail.
