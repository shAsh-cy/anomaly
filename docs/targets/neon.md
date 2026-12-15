# Target: Neon

Adapter: PostgreSQL (`tokio-postgres`, rustls) on the direct endpoint, the
pooled endpoint and a read replica. Exercised in this build only against
local PostgreSQL; the hosted TLS paths are unexercised.

## Vendor claims (retrieved 2026-12-14)

- "Neon read replicas are asynchronous, which means they are _eventually
  consistent_." (https://neon.com/docs/introduction/read-replicas)
- Pooling uses PgBouncer in transaction mode: "a server connection returns
  to the pool after each transaction completes." "PgBouncer doesn't reset a
  server connection when it returns to the pool in transaction mode."
  (https://neon.com/docs/connect/connection-pooling)
- Isolation levels: no Neon-specific page found; owner to verify. Neon runs
  PostgreSQL, so PostgreSQL's documented levels are the expectation.

## Hypotheses

- H-NEON-1: direct and pooled endpoints behave as PostgreSQL at each level:
  REPEATABLE READ is snapshot isolation (predicate G2 allowed, G-single
  forbidden), SERIALIZABLE forbids every cycle.
- H-NEON-2: the pooler does not weaken transaction isolation.
- H-NEON-3: replica reads may be stale (documented) but never fork.

## Finding versus documented behaviour

Stale reads from the asynchronous replica are documented behaviour. A long
fork on replicas (G-nonadjacent across sessions reading replicas), as Jepsen reportedly
found for Amazon RDS for PostgreSQL 17.4 in 2025 (source not confirmed in
this build; owner to verify before citing), would be a finding, as
would any anomaly forbidden by the requested level on the primary or
pooler.

## Budget

5 CU-hours and 200 MB egress per month; at most 5 transactions per second.
Free allowance (plans page): 100 CU-hours per project per month, 1 GB
storage per project, 5 GB egress per project.
