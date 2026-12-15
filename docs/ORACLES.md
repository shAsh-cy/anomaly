# External checkers (oracles)

Anomaly is compared against item-level checkers on the item projection of
the same history. This page says what each checker reads, which
projection it gets, its version and status, and the result of the
differential run. Numbers come from `evidence/differential/results.json`,
written by the command quoted below.

## Checkers

| Checker | Reads | Projection | Version | Status |
| --- | --- | --- | --- | --- |
| adya | Elle list-append EDN, JSON lines or a JSON array | item projection, exported by `anomaly convert --to elle` | adya 0.1.0 (`tools/oracles/install-adya.sh`, `cargo install --locked adya --version 0.1.0`) | run |
| Elle (elle-cli) | Elle list-append EDN | item projection, same file as adya | elle-cli, tag pinned in `tools/oracles/install-elle.sh` (commit recorded on first build) | not run: elle-cli not installed |
| AWDIT | read/write register histories | register projection (`anomaly convert --to register`; a format adapter is still needed) | none | not run (P2) |
| Plume | read/write register histories | register projection plus adapter | none | not run (P2) |
| PolySI | read/write register histories (SMT based) | register projection plus adapter | none | not run (P1) |

Why the others did not run: the session that built this tooling was not
permitted to clone or build third-party repositories, so elle-cli, AWDIT,
Plume and PolySI were never built. `tools/oracles/install-elle.sh` builds
elle-cli with Leiningen into `~/.local/opt/elle-cli` and is owner-run;
after it, `export ANOMALY_ELLE_JAR=~/.local/opt/elle-cli/elle-cli.jar` and
every command that checks with Elle (`plant`, `experiment c2`,
`differential`) runs it as well. The AWDIT, Plume and PolySI scripts are
placeholders that exit with status 2. elle-cli's own test histories with
expected results are not available without cloning its repository, so
the Elle side of the differential has no reference corpus either.

Normalised single-file runs: `tools/oracles/run-adya.sh HISTORY [MODEL]`
and `tools/oracles/run-elle.sh HISTORY [MODEL]` print one JSON verdict
(`valid`, `invalid`, `unknown`, `error` or `not-run`).

## Model mapping

adya accepts the same model names Anomaly uses (`read-uncommitted`,
`read-committed`, `repeatable-read`, `snapshot-isolation`,
`serializable`, `strong-session-snapshot-isolation`,
`strong-session-serializable`, `strict-serializable`), with Elle's
definitions. Each comparison passes the same name to both checkers with
`adya check --model list-append -c <model> --json`. Two caveats:

- `repeatable-read` follows Adya's PL-2.99 in both (G2-item proscribed,
  predicate G2 allowed), but the two disagree on what an empty point
  read is. Under ADR 0011 Anomaly treats a point read that finds no row
  as a predicate read (key equals the id), so its anti-dependency is a
  predicate edge, allowed at repeatable read. adya treats it as an item
  read of the initial state, so the same cycle is G2-item to adya. This
  is the only source of disagreement at `repeatable-read` below.
  PostgreSQL's REPEATABLE READ is snapshot isolation, so the PostgreSQL
  experiments compare against `snapshot-isolation` and `serializable`.
- adya sees no predicates, so a predicate anti-dependency can never
  reach it; agreement on `serializable` is only expected when no cycle
  needs one.

adya exit status 0 is `valid`, 1 `invalid`, 2 `unknown`, anything else
`error`.

## The item projection and unobserved appends

`anomaly_history::project::item_projection` maps every update to an Elle
append. In Anomaly's semantics an update that finds no row changes
nothing (SPEC section 3, ADR 0010), but Elle and adya treat every
committed append as applied and place an append that no read shows after
every observed element. On reference-engine histories this invented
dependencies: the first planted run (`anomaly plant --seeds 1 --budget
60`) had adya reporting G0, G1c, G-single-item, internal or lost-update
on all 13 unmutated controls, for example a committed `ap` on a row whose
insert had not yet committed.

The projection (`crates/anomaly-history/src/project/item.rs`) therefore
keeps a write only when it is known to have taken effect: an `ins`; a
write whose token some read shows; or a write by a transaction that had
already made the row live (an earlier own `ins`, `ups` or kept write,
with no own delete since). Every other write is dropped. Removing an
append only removes constraints, so this can hide an anomaly from adya
but cannot create one. A delete becomes an append of its tombstone
token, which no read shows. The export used for every external checker
(`convert_cmd::item_edn`) is this projection, unchanged. With it the
unmutated controls have no adya detections (see
`docs/PLANTED_BUGS.md`).

## Differential result

Command:

    anomaly differential --seeds 20 --budget 100 --out evidence/differential evidence/differential/pg/*.jsonl

The PostgreSQL inputs are nine family D runs on local PostgreSQL 19.0
(three seeds each at READ COMMITTED, REPEATABLE READ and SERIALIZABLE),
made with `anomaly run --target postgres --workload d --level
<rc|rr|ser> --seed <0|1|2> --duration 30s --max-txns 200` and copied to
`evidence/differential/pg/`. The reference-engine inputs are 20 seeds of
family D at each of the five engine levels, 100 transactions each. Each
history is checked by both tools against all eight models.

| Source | Histories | Comparisons (history x model) | Agree | Anomaly only | adya only |
| --- | --- | --- | --- | --- | --- |
| reference engine, read uncommitted | 20 | 160 | 160 | 0 | 0 |
| reference engine, read committed | 20 | 160 | 160 | 0 | 0 |
| reference engine, snapshot isolation | 20 | 160 | 151 | 0 | 9 |
| reference engine, SSI | 20 | 160 | 160 | 0 | 0 |
| reference engine, strict 2PL | 20 | 160 | 160 | 0 | 0 |
| PostgreSQL READ COMMITTED | 3 | 24 | 24 | 0 | 0 |
| PostgreSQL REPEATABLE READ | 3 | 24 | 22 | 0 | 2 |
| PostgreSQL SERIALIZABLE | 3 | 24 | 24 | 0 | 0 |

861 of 872 comparisons agree. adya returned no `unknown` or `error`.
There is no Anomaly-only disagreement. Elle: not run.

### Disagreements

All 11 are adya-only, at `repeatable-read` (adya reports G2-item,
Anomaly reports the history consistent): reference engine snapshot
isolation seeds 1, 2, 3, 4, 5, 7, 9, 16 and 17, and PostgreSQL REPEATABLE
READ seeds 0 and 2. The reference-engine histories are kept under
`evidence/differential/histories/`; the PostgreSQL ones are the input
files. Every cycle adya reports contains a read of a key's initial
(empty) state. Anomaly treats an empty point read as a predicate read
(ADR 0011), so the cycle is a predicate G2, which repeatable read
allows; adya treats it as an item read, so the cycle is G2-item, which
repeatable read forbids. Both tools see the cycle and classify the empty
read differently (see Model mapping). Not a bug in either tool.

An earlier run also had one `serializable` disagreement (reference
engine snapshot isolation seed 3): a read after the transaction's own
unapplied append was treated as internal, so Anomaly missed an
anti-dependency. That completeness gap is fixed (reads after the
transaction's own unapplied writes are now external), all 11 histories
above contain a G2 that Anomaly reports against `serializable`, and no
planted run is detected by adya alone.
