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

The export used for every external checker (`convert_cmd::item_edn`)
therefore drops each append whose token no read observed, except
inserts, which always create their row. A delete becomes an append of
its token, which no read can observe, so deletes are dropped too.
Removing an append only removes
constraints, so this can hide an anomaly from adya but cannot create one.
After the change the controls have no adya detections (see
`docs/PLANTED_BUGS.md`). A first version also dropped unobserved inserts;
that hid a real G2-item from adya (reference engine, snapshot isolation,
family D, seed 7), which is why inserts are kept. The projection itself
belongs to `anomaly-history` and still emits the unsafe appends; the fix
there is requested from its owner.

The cost of the drop is completeness on the adya side: when a
transaction writes a row and then deletes it, a later read of the
written version is an intermediate read (G1b) that adya cannot see,
because the delete's append is gone. This is why adya misses all 10 P3
runs in `docs/PLANTED_BUGS.md` that Anomaly reports as G1b.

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
| reference engine, snapshot isolation | 20 | 160 | 150 | 0 | 10 |
| reference engine, SSI | 20 | 160 | 160 | 0 | 0 |
| reference engine, strict 2PL | 20 | 160 | 160 | 0 | 0 |
| PostgreSQL READ COMMITTED | 3 | 24 | 24 | 0 | 0 |
| PostgreSQL REPEATABLE READ | 3 | 24 | 22 | 0 | 2 |
| PostgreSQL SERIALIZABLE | 3 | 24 | 24 | 0 | 0 |

860 of 872 comparisons agree. adya returned no `unknown` or `error`.
There is no Anomaly-only disagreement. Elle: not run.

### Disagreements

All 12 are adya-only (adya reports G2-item, Anomaly reports the history
consistent). The reference-engine histories are kept under
`evidence/differential/histories/`; the PostgreSQL ones are the input
files.

1. `repeatable-read`, 11 histories: reference engine snapshot isolation
   seeds 1, 2, 3, 4, 5, 7, 9, 16 and 17, and PostgreSQL REPEATABLE READ
   seeds 0 and 2. Every cycle adya reports contains a read of a key's
   initial (empty) state (checked for each file: all 18 cycles across
   the 11 histories). Anomaly reports 10 of the 11 as G2 against
   `serializable` (the eleventh, seed 3, is item 2), so both tools see
   the cycle; they classify the empty
   read differently (see Model mapping). Not a bug in either tool.
2. `serializable`, 1 history: reference engine snapshot isolation seed 3
   (`refdb-si-seed3.jsonl`). adya's cycle is T79 -rw-> T68 -ww-> T71
   -wr-> T77 -rw-> T79. T77 first appends token 64 to row 7 and then
   reads row 7 as empty, so the append did not apply, and T79 later
   inserts row 7. adya is right: the cycle exists. Anomaly misses it
   because it treats T77's read as internal (it follows T77's own write
   to the same row) and adds no anti-dependency for it. Removing the
   unapplied append from the history makes Anomaly report G2 at
   `serializable`. This is a completeness gap in Anomaly, not a
   soundness problem, and is reported to the checker workstream.

The same gap explains all 5 planted runs where adya detects the bug and
Anomaly does not (`docs/PLANTED_BUGS.md`, Checker disagreements): in
each, removing every write that a later read in the same transaction
shows was not applied (point reads and predicate-read rows) makes
Anomaly detect the claimed-model violation.
