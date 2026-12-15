# Design

This page describes how Anomaly is built and why. The semantics it
implements are in `docs/theory/SPEC.md`; decisions taken during the build
are in `docs/adr/`.

## Data flow

```
anomaly-workload      seeded generator (families A to E) -> transaction plans
        |
anomaly-runner        processes, sessions, pacing, budgets, faults, retries
        |
anomaly-target        Target / Session traits, capabilities, budgets
        |
anomaly-adapters      PostgreSQL, SQLite, Turso, libSQL (HTTP), Worker (HTTP)
        |                       (or anomaly-refdb, the reference engine)
        v
history.jsonl         header + invoke/ok/fail/info operations (ADR 0006)
        |
anomaly-history       streaming reader with limits; Elle EDN/JSON import
        |               and export; item projection
anomaly-core          version orders -> edges -> cycles -> classes -> models
        |
report.json           verdict per model, anomalies, witness edges, proofs
        |
  CLI text / narrate    anomaly-wasm -> web UI (renders the report only)
```

A run writes `runs/<time>-<target>/history.jsonl` and `run.json`; `anomaly
check` turns a history into a report. The same `anomaly-core` crate runs in
the CLI, the planted-bug harness (`anomaly plant`), the field experiments
(`anomaly experiment`), the benchmarks and the browser (R1). The UI never
infers anything: it draws the witness cycle and the per-edge justification
that Rust produced.

## Crates

| Crate | Role |
| --- | --- |
| `anomaly-history` | Wire types (history, report, proof, classes), the JSONL reader, Elle import and export, item projection, SplitMix64. Generated TypeScript types and JSON Schemas come from these types (ts-rs, schemars). |
| `anomaly-core` | The checker. Interns the history, infers per-row version orders from traces, derives item edges (ww, wr, rw), predicate edges (rules H1 to H8), order edges (process, session, real time), finds strongly connected components, searches for a minimal witness cycle per class, classifies it and decides each model. |
| `anomaly-oracle-brute` | The soundness oracle: enumerates every completion of a small history (commit choices for `info` transactions, positions of unobserved writes, version choices) and decides each model by definition. Also the bounded enumerator of all histories within small bounds, and a random history generator. |
| `anomaly-refdb` | Deterministic MVCC reference engine with five levels (RU, RC, SI, SSI, S2PL), 14 planted mutations, and exhaustive schedule exploration. Ground truth for the planted-bug table and the cross-check. |
| `anomaly-workload` | Seeded generators for the five families. |
| `anomaly-target` | The adapter contract: `Target`, `Session`, capabilities, isolation levels, endpoints, budgets, the sentinel table name. |
| `anomaly-adapters` | One adapter per engine, all using bound parameters; hosted variants enforce TLS and budgets in code. |
| `anomaly-runner` | Drives sessions concurrently with tokio, records every invoke and completion, enforces per-target budgets under a per-user lock, injects faults, keeps retention. |
| `anomaly-faultproxy` | TCP proxy on loopback that delays, drops and resets connections. |
| `anomaly-cli` | The `anomaly` binary: check, explain, run, init, convert, enumerate, plant, experiment, differential, bench, scenarios. |
| `anomaly-wasm` | `check_str` and `narrate_str` for the browser, run in a Web Worker. |

Outside the crates: `targets/cloudflare/` (a Worker exposing D1 and a
SQLite-backed Durable Object over a small HTTP contract,
`docs/schema/worker-contract.md`), `web/` (SolidJS UI), `scripts/gen/`
(TypeScript generators that turn `evidence/` into docs tables and UI data).

## The checker

1. **Versions.** Every write appends a globally unique token to the row's
   `trace`, so a read's result names the exact version it saw. Per row,
   observed traces must be prefixes of one longest trace; that gives the
   version order of installed versions (ADR 0010). Writes never observed
   have no position, and every rule states how it stays sound without one.
2. **Item edges.** As in Elle: ww between consecutive installed versions,
   wr from a version's writer to its readers, rw from a reader to the
   writer of the next version. Every update also reads the version it
   replaces (ADR 0010).
3. **Predicate edges.** For a predicate read of P and a row it did not
   return, the version it saw lies among the row's versions that do not
   satisfy P. The workload keeps that candidate set an interval of the
   version order (monotone `attr`, half-open ranges in families A and B),
   so two bound edges, from the writer of the earliest candidate and to the
   writer of the version after the latest, stand for the whole set. Each
   derived edge is a path of one dependency plus ww edges, so cycle
   classes are preserved. Aggregates use distinct powers of two as weights,
   so a SUM names exactly which rows it counted. Rules H1 to H8 and their
   amendments are in SPEC sections 4 to 4.2.
4. **Cycles.** Tarjan's algorithm on the union graph, then, per class, a
   bounded search for a short cycle using only the allowed edge kinds
   (for example, G-single: exactly one rw edge). The class is recomputed on
   the simple cycle found. Each model forbids a fixed set of classes
   (`docs/theory/MODELS.md`).
5. **Proofs.** Every edge in a witness carries its justification: the
   operation indices, the versions involved and the rule that derived it.
   `narrate` turns that into text; the UI renders the same structure.

The whole pipeline is polynomial: no step searches over version orders or
commit choices. The cost is completeness, which is measured, not assumed:
`docs/theory/ENUMERATION.md` reports how many oracle-inconsistent histories
the checker reports.

## Soundness validation

The checker is compared with the oracle on every history within small
bounds (tiny, deletes, small, wide) and on random histories; a history the
checker calls inconsistent with a model that the oracle calls consistent is
a violation, and the gate requires zero. Independently, every unmutated
reference-engine run is checked against the models its level implements.
Both found real false positives during the build (`docs/WHAT_I_GOT_WRONG.md`);
an independent review found three more that neither could see, because the
oracle shared the checker's assumptions (ADR 0011). The oracle checks the
checker, not the definitions.

## Alternatives considered and rejected

- **SAT or SMT encoding (as Vbox and Troubadour do).** Encoding the unknown
  version orders and predicate reads as constraints is complete for
  arbitrary predicates, and Troubadour proves completeness. It is also
  exponential in the worst case and its cost depends on the solver. Anomaly
  restricts the workload instead, so that the unknowns are intervals and
  inference is polynomial, with no search; it gives up completeness for
  general predicates (bounded ranges are sound but incomplete) and gains
  a predictable cost and a proof per edge.
- **Whole-table version-set reads or statement instrumentation (TxCheck
  instruments statements).** Reading the whole table, or instrumenting
  statements to recover the full version set a predicate saw, removes the unknowns but costs a scan per predicate,
  changes the workload's contention, and does not work through proxies or
  hosted services that only return query results. Anomaly infers the set
  from the result itself.
- **White-box certificates (as Emme does).** Recovering version
  certificates from inside the database gives exact dependencies but needs
  access to internals (system columns, logs) that hosted services and
  proxies do not expose, and per-engine code. Anomaly is black-box: it uses
  only SQL results.
- **A Python runner.** A Python driver would be quicker to write, but the
  runner shares types with the checker, must be deterministic, must enforce
  budgets in the same code that the tests exercise, and must compile to one
  binary. ADR 0001.
- **PyO3 bindings.** Exposing the checker to Python adds a second build and
  a second API surface to keep in step with no consumer in this project;
  histories are files, so any language can produce them.
- **A force-directed graph library.** Witness cycles are minimised and
  have a few transactions. A force layout is non-deterministic, moves while the
  reader looks at it and adds a large dependency; a ring layout keeps cycle
  order readable. ADR 0003.
- **Supabase as a target.** Excluded because its terms prohibit
  competitive analysis. ADR 0004.

## Boundaries

Hosted adapters exist and are tested against local equivalents, but this
build made no hosted calls (ADR 0005). Budgets are enforced in code per
target and per user; a run refuses to start without the sentinel table
that `anomaly init` creates, and refuses hosted runs unless private result
paths are git-ignored. See `docs/THREAT_MODEL.md` and
`docs/AUDIT_POLICY.md`.
