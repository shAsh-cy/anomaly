# DRAFT: Search-free inference of predicate dependencies for black-box isolation checking

DRAFT. Generated structure and numbers; the owner rewrites the prose. Every
number is filled by `node scripts/gen/all.ts` from files under `evidence/`
(each number sits between HTML comment markers naming its key); do not
edit numbers by hand.

## 1. Introduction

Black-box isolation checkers record a history of transactions against a
database and decide whether some execution allowed by an isolation level
explains it. Item-level checkers such as Elle infer dependencies between
reads and writes of individual keys and scale to large histories. SQL
transactions also read by predicate: a `WHERE` clause or an aggregate
depends on rows it did not return, and Adya's definitions of the
predicate classes (G2 as opposed to G2-item, for example) depend on those
dependencies. The checkers that handle predicates found in a limited
search (`docs/RELATED_WORK.md`) do so by search (SAT or SMT), by
instrumenting statements, or by white-box access to the database.

This draft describes Anomaly, which infers predicate dependencies without
search by designing the workload so that the version a predicate read
observed lies in an interval of each row's version order. Contributions:

1. Inference rules for predicate reads and aggregates over a designed
   relational workload, with a soundness argument per rule (section 4).
2. Validation of soundness against a brute-force oracle on
   <!--n:enum.total-->2,400,354<!--/n--> enumerated and random histories, with
   <!--n:enum.violations-->0<!--/n--> violations (section 6.1).
3. A planted-bug evaluation on a reference MVCC engine and a local study
   of PostgreSQL, compared with adya on the item projection of the same
   histories (sections 6.2, 6.3).
4. A measured cost relative to a parse floor (section 6.4).

## 2. Background

Histories, operations with invoke and ok, fail or info completions;
Adya's direct serialization graph with ww, wr and rw edges, item and
predicate variants; the classes G0, G1a, G1b, G1c, G-single, G2-item, G2
and the session and real-time variants; the models from read uncommitted
to strict serializable (`docs/theory/MODELS.md`). Elle's list-append
traces make the version order of each key observable.

## 3. Workload design

Rows carry an append-only `trace`, a predicate attribute `attr`, a weight
`2^wbit` and a group. Five families: A (monotone `attr`, `attr >= a`,
inserts, aggregates), B (pre-inserted rows, `attr <= b`, deletes), C
(bounded ranges, inserts and deletes), D (list append, items only), E
(sessions and replicas). Each table exists with and without an index on
`attr`. `docs/theory/SPEC.md` sections 1, 2 and 6.

## 4. Inference rules and soundness

Version orders from trace prefixes; every update reads the version it
replaces (ADR 0010). For a predicate read R and a row it did not return,
the candidate versions R could have seen are those that do not satisfy
P; with monotone `attr` and half-open predicates they are contiguous, and
two bound edges represent them (H3, H4, H5). Aggregates over distinct
powers of two identify the rows they counted (H6). Upserts, locking reads
and indeterminate writers (H7, H8). The rules as first written were
refuted in several places; the amended rules are in SPEC sections 4.1 and
4.2 and the arguments and counterexamples in `docs/theory/SOUNDNESS.md`.

## 5. Implementation

One Rust crate checks histories in the command line tool, the planted-bug
harness, the field experiments and the browser (WebAssembly). Polynomial
pipeline: interning, version orders, edges, strongly connected
components, class-constrained cycle search, minimisation, model decision,
proofs. `docs/DESIGN.md`.

## 6. Evaluation

### 6.1 Soundness (C1)

| Set | Histories | Completeness |
| --- | --- | --- |
| tiny | <!--n:enum.tiny.histories-->17,685<!--/n--> | <!--n:enum.tiny.completeness-->90.7%<!--/n--> |
| deletes | <!--n:enum.deletes.histories-->2,362<!--/n--> | <!--n:enum.deletes.completeness-->98.0%<!--/n--> |
| small | <!--n:enum.small.histories-->395,222<!--/n--> | <!--n:enum.small.completeness-->88.3%<!--/n--> |
| wide | <!--n:enum.wide.histories-->985,085<!--/n--> | <!--n:enum.wide.completeness-->98.1%<!--/n--> |
| random | <!--n:enum.random.histories-->1,000,000<!--/n--> | <!--n:enum.random.completeness-->50.2%<!--/n--> |

Violations over all sets: <!--n:enum.violations-->0<!--/n-->. Completeness
is the share of histories the oracle finds inconsistent with at least one
model that the checker also reports inconsistent. The bounds and what they do not prove are in
`docs/theory/ENUMERATION.md` and SOUNDNESS.md.

### 6.2 Planted bugs (C2)

Detections at the claimed model over all families and seeds (Anomaly,
adya). Elle was not run.

| Bug | Anomaly | adya |
| --- | --- | --- |
| B1 | <!--n:plant.B1.anomaly-->80/80<!--/n--> | <!--n:plant.B1.adya-->80/80<!--/n--> |
| B2 | <!--n:plant.B2.anomaly-->100/100<!--/n--> | <!--n:plant.B2.adya-->100/100<!--/n--> |
| B3 | <!--n:plant.B3.anomaly-->92/100<!--/n--> | <!--n:plant.B3.adya-->89/100<!--/n--> |
| B4 | <!--n:plant.B4.anomaly-->0/100<!--/n--> | <!--n:plant.B4.adya-->0/100<!--/n--> |
| B5 | <!--n:plant.B5.anomaly-->66/80<!--/n--> | <!--n:plant.B5.adya-->61/80<!--/n--> |
| B6 | <!--n:plant.B6.anomaly-->100/100<!--/n--> | <!--n:plant.B6.adya-->100/100<!--/n--> |
| B7 | <!--n:plant.B7.anomaly-->1/40<!--/n--> | <!--n:plant.B7.adya-->1/40<!--/n--> |
| P1 | <!--n:plant.P1.anomaly-->79/80<!--/n--> | <!--n:plant.P1.adya-->77/80<!--/n--> |
| P2 | <!--n:plant.P2.anomaly-->41/60<!--/n--> | <!--n:plant.P2.adya-->37/60<!--/n--> |
| P3 | <!--n:plant.P3.anomaly-->10/20<!--/n--> | <!--n:plant.P3.adya-->10/20<!--/n--> |
| P4 | <!--n:plant.P4.anomaly-->22/80<!--/n--> | <!--n:plant.P4.adya-->0/80<!--/n--> |
| P5 | <!--n:plant.P5.anomaly-->58/60<!--/n--> | <!--n:plant.P5.adya-->58/60<!--/n--> |
| P6 | <!--n:plant.P6.anomaly-->0/40<!--/n--> | <!--n:plant.P6.adya-->0/40<!--/n--> |
| P7 | <!--n:plant.P7.anomaly-->7/40<!--/n--> | <!--n:plant.P7.adya-->0/40<!--/n--> |

Bugs detected by Anomaly and never by adya:
<!--n:plant.anomaly_only_bugs-->2<!--/n-->. False positives in unmutated
controls: Anomaly <!--n:plant.fp.anomaly-->0<!--/n-->, adya
<!--n:plant.fp.adya-->0<!--/n-->. Misses and wrong class predictions are
listed in `docs/PLANTED_BUGS.md`.

### 6.3 Local PostgreSQL (C2)

Families A and C, with and without the index, 10 seeds each.

| Level | Runs | Not serializable (Anomaly) | Not serializable (adya) | Anomaly only (predicate G2) | Violations of the level |
| --- | --- | --- | --- | --- | --- |
| READ COMMITTED | <!--n:c2.rc.runs-->40<!--/n--> | <!--n:c2.rc.anomaly_ser-->40<!--/n--> | <!--n:c2.rc.adya_ser-->40<!--/n--> | <!--n:c2.rc.headline-->0<!--/n--> | <!--n:c2.rc.claimed-->0<!--/n--> |
| REPEATABLE READ | <!--n:c2.rr.runs-->40<!--/n--> | <!--n:c2.rr.anomaly_ser-->28<!--/n--> | <!--n:c2.rr.adya_ser-->26<!--/n--> | <!--n:c2.rr.headline-->2<!--/n--> | <!--n:c2.rr.claimed-->0<!--/n--> |
| SERIALIZABLE | <!--n:c2.ser.runs-->40<!--/n--> | <!--n:c2.ser.anomaly_ser-->0<!--/n--> | <!--n:c2.ser.adya_ser-->0<!--/n--> | <!--n:c2.ser.headline-->0<!--/n--> | <!--n:c2.ser.claimed-->0<!--/n--> |

PostgreSQL REPEATABLE READ is snapshot isolation, which allows write skew;
these are expected behaviours, not bugs. Differential on family D:
<!--n:diff.agree-->861<!--/n--> of <!--n:diff.total-->872<!--/n--> verdicts
agree with adya; the <!--n:diff.disagreements-->11<!--/n--> disagreements
are explained in `docs/ORACLES.md`.

### 6.4 Cost (C3)

Median times on a shared, loaded host; ratios inside one run are the
meaningful figures.

| Family, ops | Total / floor | Predicate / floor | adya / Anomaly |
| --- | --- | --- | --- |
| D, 100,000 | <!--n:bench.d.100000.total_over_floor-->1.89<!--/n--> | <!--n:bench.d.100000.predicate_over_floor-->0.03<!--/n--> | <!--n:bench.d.100000.adya_ratio-->1.14<!--/n--> |
| D, 1,000,000 | <!--n:bench.d.1000000.total_over_floor-->1.94<!--/n--> | <!--n:bench.d.1000000.predicate_over_floor-->0.03<!--/n--> | <!--n:bench.d.1000000.adya_ratio-->1.13<!--/n--> |
| A, 100,000 | <!--n:bench.a.100000.total_over_floor-->1.98<!--/n--> | <!--n:bench.a.100000.predicate_over_floor-->0.22<!--/n--> | |
| C, 100,000 | <!--n:bench.c.100000.total_over_floor-->2.07<!--/n--> | <!--n:bench.c.100000.predicate_over_floor-->0.21<!--/n--> | |

Between 11,000 and 114,000 operations the predicate stage on families A and
C grows with an exponent of 1.06 and 1.11 (`docs/BENCHMARKS.md`, Growth).
An earlier version grew with exponents 1.70 and 2.22; that version scanned
every row the history had ever held for each predicate read; the fix
indexes the rows that can take a predicate edge and caches per-row and
per-predicate results. Families A and C were
not run at 1,000,000 operations.

## 7. Field study method

Hosted services are checked only by the owner, within budgets enforced in
code and under each provider's terms (`docs/AUDIT_POLICY.md`,
`docs/RUNBOOK_AUDIT.md`). Results against named vendors are not part of
this draft.

## 8. Related work

Elle, adya, AWDIT, Plume, PolySI, Viper, Cobra (key-value); Vbox and
Troubadour (predicates by search); TxCheck (statement instrumentation);
Emme (white-box certificates). `docs/RELATED_WORK.md`.

## 9. Limitations

Exact only for the designed workload; bounded ranges are incomplete.
Soundness validated within small bounds and argued beyond them; the
oracle and checker can share a misreading of a definition (ADR 0011 was
found by review, not by the gate). One read-uncommitted shape is outside
the oracle. Elle and hosted targets not run. Superlinear predicate stage.
