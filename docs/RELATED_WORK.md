# Related work

Anomaly is not the first checker to handle predicates. This page describes
the prior work it builds on and differs from. Entries were checked against
the listed sources on 2026-12-14; "not confirmed" marks details that could
not be read in a primary source (several papers were only available as PDFs
that could not be extracted) and that the owner verifies before public use.

## Item-level and key-value checkers

- **Elle.** Kingsbury and Alvaro, "Elle: Inferring Isolation Anomalies from
  Experimental Observations", PVLDB 14(3):268-280, 2021 (arXiv 2003.10554,
  2020). Infers item dependencies from list-append and register histories;
  the paper states it detects every anomaly in Adya's formalism except for
  predicates. Code: https://github.com/jepsen-io/elle.
- **adya** (Rust crate, 0.1.0, October 2026). Described on crates.io as a
  black-box transactional isolation checker and a JVM-free alternative to
  Elle. Its announcement lists G0, G1a, G1b, G1c, G-single, G-nonadjacent
  and G2-item with process and real-time variants; it reads elle-cli JSON,
  JSONL and Jepsen EDN and has a runner for SQLite, PostgreSQL and MySQL.
  It does not mention predicates. https://crates.io/crates/adya.
- **AWDIT.** Moldrup and Pavlogiannis, PLDI 2025 (arXiv 2504.06975).
  Checks RC, RA and CC on key-value histories, O(n^{3/2}) for RC and RA and
  O(n k) for CC, with a matching conditional lower bound. Repository URL not
  confirmed.
- **Plume.** Liu, Gu, Wei and Basin, OOPSLA 2024. Checks weak isolation
  levels via transactional anomalous patterns. A Rocq mechanisation of the
  patterns (Gu, Liu and Wei, arXiv 2610.07665, October 2026) found the
  history model underspecified and refined the Read Atomicity
  characterisation; the refinements were folded into Plume.
- **PolySI** (PVLDB 16), **IsoVista** (PVLDB 17, RC, RR, RA, TCC, SI with
  visualisation), **Viper** (EuroSys 2023, SI), **Cobra** (OSDI 2020,
  serializability), **VeriStrong** ("Fast Verification of Strong Database
  Isolation", PVLDB 19, SER and SI), **MTC** (arXiv 2504.02344, 2025,
  mini-transactions), **Boomslang** ("Making Transaction Isolation Checking
  Practical", arXiv 2604.20587, April 2026, SMT-based, arbitrary operation
  types). All work on key-value histories as far as their abstracts say;
  Boomslang's treatment of predicates is not confirmed.

## Checkers that handle predicates

- **Vbox.** Sun and Zou, "Vbox: Efficient Black-Box Serializability
  Verification", arXiv 2503.05163, 2025. Adds support for predicate
  operations within a SAT formulation; serializability only. No public code
  found.
- **Troubadour.** Pick et al., "Checking Observational Correctness of
  Database Systems", OOPSLA 2025. SMT-based; a history is observationally
  correct iff a correct execution under the isolation level exists. Note
  that its "SSI" is strict snapshot isolation (SI with real-time order), not
  serializable snapshot isolation. Exact level list, predicate encoding and
  history sizes not confirmed.
- **TxCheck.** Jiang, Liu, Rigger and Su, OSDI 2023. SQL-level
  instrumentation and statement-dependency graphs; a bug-finding oracle
  rather than a history checker. How it uses predicate dependencies in its
  verdict is not confirmed.
- **Emme and Enne.** "Validating Database System Isolation Level
  Implementations with Version Certificate Recovery", EuroSys 2024, and a
  TOCS 2026 extension. White-box: they recover version certificates from
  the database; support predicates; evaluated on PostgreSQL, CockroachDB
  and TiDB. Details from search snippets, not confirmed.
- **Complexity results.** Bouajjani, Enea and Roman-Calvo, "On the
  Complexity of Checking Mixed Isolation Levels for SQL Transactions"
  (arXiv 2505.18409). Reportedly NP-complete with SQL predicates in general;
  not confirmed. This is the expected reason Anomaly restricts its workload.
- **Jepsen, "Bugbash 2026: Paranormal Forms"** (March 2026,
  https://jepsen.io/blog/2026-03-26-bugbash). Discusses predicates as an
  open problem: correctness depends on "the entire universe of objects",
  and one way out would be to "prove exactly which invisible version was
  selected".

## How Anomaly differs

The claim Anomaly makes, and the only wording public text uses: a
polynomial, search-free inference of predicate dependencies for a designed
relational workload, with a written soundness argument validated by
exhaustive small-scope enumeration; it distinguishes levels that differ
only on predicates (for example G2 versus G2-item), does not read whole
tables to recover version sets, and checks item histories in time close
to parsing them (measured against adya; Elle was not run, and the
predicate stage grows faster than linearly in the measured range).

- Key-value checkers cannot see an anomaly that exists only through a
  predicate read when given the item projection of a relational history.
  The planted-bug table measures this.
- Vbox and Troubadour handle predicates by search (SAT or SMT). Anomaly
  avoids search by designing the workload so that the version a predicate
  read observed lies in an interval of a known version order. The cost is a
  restricted workload: monotone `attr` and half-open predicates are exact;
  bounded ranges are sound but incomplete. Troubadour has a completeness
  theorem that Anomaly does not.
- Emme and Enne need white-box version certificates. Anomaly is black-box
  and needs only SQL results, so it is designed to work through proxies and
  hosted services; this build ran it only on local targets.

## Novelty risk

A limited literature search on 2026-12-14 found no work doing polynomial,
search-free, black-box predicate-dependency inference from a designed SQL
workload. The search was a few queries and several papers could not be read
in full, so residual risk remains; see `docs/STATUS.md`.
