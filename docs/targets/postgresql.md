# Target: PostgreSQL (local)

Adapter: PostgreSQL, against a user-local PostgreSQL 19 cluster under
`.local-data/pg/`, directly and through the fault proxy.

## Documented behaviour

PostgreSQL documents READ COMMITTED, REPEATABLE READ (implemented as
snapshot isolation) and SERIALIZABLE (serializable snapshot isolation).
Under REPEATABLE READ, write skew, including through predicates, is allowed.

## Hypotheses (the C2 headline experiment)

- No anomaly at SERIALIZABLE from any checker.
- Predicate G2 at REPEATABLE READ on families A and C, reported by Anomaly
  and not by item-level checkers given the item projection.
- G-single never at REPEATABLE READ (first-committer-wins).

Results are in `docs/FIELD_STUDY.md`.
