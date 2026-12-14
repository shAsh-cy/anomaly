# Roadmap

Out of scope for the first build, listed so that nobody builds them by
accident:

- Joins and multi-table predicates.
- Predicates on non-numeric columns, `LIKE`, and `NULL` semantics.
- MySQL and MariaDB adapters.
- A Rocq or Lean mechanisation of the soundness argument.
- A linearizability checker.
- History shrinking beyond witness minimisation.
- Any server-side hosting of the checker.
- User accounts.
- A dedicated dirty-write (ANSI P0) class for writes over uncommitted versions (reported as G1b today, ADR 0010).
