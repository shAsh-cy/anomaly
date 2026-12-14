# Target: Turso (open-source engine and Turso Cloud)

Adapters: the `turso` Rust crate in-process (and in a child process), and
libSQL remote over HTTP for Turso Cloud. The local engine is exercised in
this build; Turso Cloud is tested only against an in-test fake server.

## Vendor claims (retrieved 2026-12-14)

- "With MVCC (Multi-Version Concurrency Control), multiple connections can
  write simultaneously." "If two transactions touch the same rows, one will
  receive a conflict error and must roll back and retry."
  (https://docs.turso.tech/tursodb/concurrent-writes.md)
- Snapshot isolation for reads in libSQL, and snapshot isolation for
  `BEGIN CONCURRENT`: owner to verify (not read directly in a primary page).

## Hypotheses

- H-TURSO-1: default mode is serializable (single writer).
- H-TURSO-2: MVCC mode with `BEGIN CONCURRENT` provides snapshot isolation:
  G-single forbidden; G2-item and predicate G2 allowed.

## Finding versus documented behaviour

Write skew under `BEGIN CONCURRENT` is expected for snapshot isolation. A
lost update (G-single), a fractured read, or any cycle in default mode
would be a finding. Findings in the open-source engine may be documented in
this repository; upstream issues are filed by the owner.

## Budget (Turso Cloud)

100,000 rows written per month; at most 5 transactions per second. Free
allowance (pricing page): 500 million rows read and 10 million rows written
per month.
