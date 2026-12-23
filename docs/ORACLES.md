# External checkers (oracles)

Anomaly is compared against item-level checkers on the item projection of
the same history. This page says what each checker reads, which
projection it gets, its version and status, how Anomaly agrees with
elle-cli's own test histories, and the result of the differential run.
Numbers come from `evidence/oracles/elle-reference.json` and
`evidence/differential/results.json`, written by the commands quoted
below.

## Checkers

| Checker | Reads | Projection | Version | Status |
| --- | --- | --- | --- | --- |
| adya | Elle list-append EDN, JSON lines or a JSON array | item projection, exported by `anomaly convert --to elle` | adya 0.1.0 (`tools/oracles/install-adya.sh`, `cargo install --locked adya --version 0.1.0`) | run |
| Elle (elle-cli) | Elle list-append EDN or JSON | item projection, same file as adya, without `:index` (ADR 0025) | elle-cli tag 0.1.11, commit e63ee8036a9d94fd33a440c90d7855b1d702e460, Elle 0.2.7 (`tools/oracles/install-elle.sh`) | run |
| AWDIT | read/write register histories | register projection (`anomaly convert --to register`; a format adapter is still needed) | none | not run (P2) |
| Plume | read/write register histories | register projection plus adapter | none | not run (P2) |
| PolySI | read/write register histories (SMT based) | register projection plus adapter | none | not run (P1) |

`tools/oracles/install-elle.sh` clones elle-cli into
`~/.local/opt/elle-cli/src`, checks out the pinned commit and builds the
standalone jar with Leiningen into `~/.local/opt/elle-cli/elle-cli.jar`.
It is root-free and idempotent: with the jar present and built from the
pinned commit it only prints the Java, Leiningen, elle-cli and Elle
versions. `tools/oracles/env.sh` exports `ANOMALY_ELLE_JAR` when the jar
exists; every command that checks with Elle (`plant`, `experiment c2`,
`differential`, `elle-reference`) then runs it. The AWDIT, Plume and
PolySI scripts are placeholders that exit with status 2.

Normalised single-file runs: `tools/oracles/run-adya.sh HISTORY [MODEL]`
and `tools/oracles/run-elle.sh HISTORY [MODEL]` print one JSON verdict
(`valid`, `invalid`, `unknown`, `timeout`, `out-of-memory`, `error` or
`not-run`).

## How Elle is run

ADR 0025 has the reasons; in short:

- Every Elle check runs in a long-lived JVM that executes
  `tools/oracles/elle-batch.clj` (embedded in the `anomaly` binary). The
  driver parses elle-cli's own options and checks each file with
  elle-cli's own reader and `check-history`, so a verdict equals that of
  `java -jar elle-cli.jar` with the same arguments. One JVM per
  concurrent caller is pooled and stopped when the caller finishes.
- Per history: a timeout (default 300 s; `ANOMALY_ELLE_TIMEOUT` or
  `--elle-timeout`), after which the JVM is killed and the status is
  `timeout`; a heap limit (`-Xmx`, default `1g`; `ANOMALY_ELLE_HEAP` or
  `--elle-heap`) with `-XX:+ExitOnOutOfMemoryError`, reported as
  `out-of-memory`. Both are recorded in each evidence file
  (`elle_config`).
- Elle gets the EDN without `:index` (ADR 0026). With `:index`, Elle
  0.2.7 can deadlock in its G1a and G1b searches (`get-index` inside a
  fold on a sparse `jepsen.history`); elle-cli's own test suite skips
  twelve list-append cases for that reason (`skipped-cases` in its
  `test/elle_cli/elle_cli_test.clj`, citing jepsen-io/elle#32). The
  reference results below show the effect.
- `anomaly differential` runs Elle three times per history, once per
  group of models that share a dependency graph in Elle (against
  serializable, strong-session-serializable and strict-serializable),
  and derives each model's verdict from the anomalies found with Elle's
  own rule. `--elle-crosscheck N` also runs Elle once per model on the
  first N engine histories and records agreement (Cross-check below);
  `--elle-per-model` uses per-model runs throughout.
- Benchmarks: `Elle::time_one(history, model, cold)` in
  `crates/anomaly-cli/src/elle_jvm.rs` returns wall time, Elle's own
  time inside the JVM and the status (with `cold`, a fresh JVM, start-up
  included); `anomaly elle-time FILE --model M [--cold]` prints the same
  as JSON.

## Elle's own test histories

Command:

    anomaly elle-reference --timeout 20 --out evidence/oracles/elle-reference.json

The corpus is elle-cli's `test/test-data` at the pinned commit, with the
case list, per-case consistency model and expected results
(`<case>-result.json`) of its `test/elle_cli/elle_cli_test.clj`. Each of
the 32 list-append cases is:

- checked by the pinned elle-cli twice, on the file as published and
  without `:index`;
- imported by Anomaly's Elle importer (`anomaly_history::elle`, the code
  behind `anomaly check FILE.edn` and `anomaly check FILE.json`) and
  checked by Anomaly against all eight models.

None of the corpus files has `:f`. elle-cli's list-append checker does
not read it; Anomaly's importer reads an operation without `:f` as a
transaction when its `:value` is a vector of micro-operations, and
rejects any other operation without `:f` with its line. (Until this
change the importer skipped such operations, so every case imported as
an empty, consistent history.)

Agreement compares Anomaly's verdict for the case's model with the
verdict elle-cli's suite expects. The 72 cases of other elle-cli models
(rw-register 28, cas-register 7, bank 4, sequential 4, mutex 2,
comments, counter, set, set-full and long-fork 1 each) are out of scope:
Anomaly imports list-append histories only.

Results (`evidence/oracles/elle-reference.json`, limits in its
`elle_config`):

| Measure | Value |
| --- | --- |
| Cases | 32 |
| Anomaly agrees with the expected verdict | 22 |
| Anomaly completeness: unobserved append position (ADR 0010) | 8 |
| elle-behaviour: unknown on an empty transaction graph | 2 |
| Pinned elle-cli reproduces the expected verdict, as published | 25 |
| Pinned elle-cli reproduces the expected verdict, without `:index` | 32 |
| Per-model comparisons that agree | 178 of 208 |

Every case the pinned elle-cli did not reproduce as published ended in
the 20 s timeout (the deadlock of ADR 0026); without `:index` all 32
finish with the expected verdict. Whether the deadlock strikes depends
on thread timing: an earlier run of the same command reproduced 24 as
published. Where both forms finished, their verdicts are the same.

| Case | Model | elle-cli expects | Pinned elle-cli, as published | Pinned elle-cli, without `:index` | Anomaly | Category |
| --- | --- | --- | --- | --- | --- | --- |
| paper-example | strict-serializable | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| gh-30 | serializable | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| valid-empty | strict-serializable | unknown | unknown | unknown | valid | elle-behaviour: unknown on an empty transaction graph |
| valid-single-append-read | strict-serializable | valid | valid | valid | valid | agree |
| valid-multiple-appends | strict-serializable | valid | valid | valid | valid | agree |
| valid-different-keys | strict-serializable | valid | valid | valid | valid | agree |
| valid-read-empty | strict-serializable | unknown | unknown | unknown | valid | elle-behaviour: unknown on an empty transaction graph |
| valid-append-only | strict-serializable | valid | valid | valid | valid | agree |
| valid-multiple-processes | strict-serializable | valid | valid | valid | valid | agree |
| anomaly-g0-cycle | strict-serializable | invalid | invalid | invalid | invalid | agree |
| anomaly-g1b-intermediate-read | strict-serializable | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| anomaly-g1c-circular-information-flow | strict-serializable | invalid | invalid | invalid | invalid | agree |
| anomaly-g-single-item | strict-serializable | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| anomaly-g2-item | strict-serializable | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| anomaly-incompatible-order | strict-serializable | invalid | invalid | invalid | invalid | agree |
| anomaly-lost-update | strict-serializable | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| anomaly-dirty-update | strict-serializable | invalid | timeout | invalid | invalid | agree |
| anomaly-future-read | strict-serializable | invalid | invalid | invalid | invalid | agree |
| anomaly-duplicate-elements | strict-serializable | invalid | invalid | invalid | invalid | agree |
| anomaly-g1a-aborted-read | strict-serializable | invalid | timeout | invalid | invalid | agree |
| anomaly-internal | strict-serializable | invalid | timeout | invalid | invalid | agree |
| anomaly-partial-read-diff-processes | strict-serializable | invalid | timeout | invalid | invalid | agree |
| anomaly-partial-read-single-txn | strict-serializable | invalid | timeout | invalid | invalid | agree |
| anomaly-append-too-many-partial-read | strict-serializable | invalid | invalid | invalid | invalid | agree |
| anomaly-append-too-many-partial-read-ext | strict-serializable | invalid | timeout | invalid | invalid | agree |
| anomaly-partial-read-twice | strict-serializable | invalid | invalid | invalid | invalid | agree |
| internal-unknown-prefix | strict-serializable | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| dirty-update-info-fail | strict-serializable | invalid | timeout | invalid | invalid | agree |
| model-read-uncommitted | read-uncommitted | valid | valid | valid | valid | agree |
| model-snapshot-isolation | snapshot-isolation | invalid | invalid | invalid | valid | Anomaly completeness: unobserved append position (ADR 0010) |
| model-read-committed | read-committed | valid | valid | valid | valid | agree |
| valid-info-read | strict-serializable | valid | valid | valid | valid | agree |

### Disagreements on the reference histories

- **Anomaly completeness: unobserved append position (ADR 0010)**
  (8 cases: paper-example, gh-30, g1b-intermediate-read,
  g-single-item, g2-item, lost-update, internal-unknown-prefix,
  model-snapshot-isolation). Elle treats every committed append as
  applied and places an append no read observes after the observed
  ones. Anomaly imports an Elle append as `ap`, an update that may have
  found no row and changed nothing (SPEC section 3, ADR 0010), so an
  append that no read observes has no known position and contributes no
  dependency. Each of these cases needs such an append for its cycle;
  for g2-item, adding a final transaction that reads both keys makes
  Anomaly report serializable violated (checked by hand). The
  unobserved append of each case is in the case's `note` in the
  evidence file. Anomaly reports less, never more: a known completeness
  gap, not a soundness problem. The checker is not changed to match
  Elle.
- **Fixed: read of an own later append** (future-read,
  `test-data/list-append-anomaly-future-read.json`). A transaction reads
  `[1]` and then appends `1` itself. No execution allows this in any
  model; Elle reports `future-read`. This comparison first showed that
  Anomaly reported nothing; it now reports `internal` (regression
  `fuzz/regressions/future-read.jsonl`) and agrees with Elle.
- **elle-behaviour: unknown on an empty transaction graph** (valid-empty,
  valid-read-empty). elle-cli's suite expects `:unknown` because the
  history has no dependency edges (`empty-transaction-graph`); Anomaly
  reports the history consistent.

Per-model comparison: for the cases whose model is strict-serializable
and whose expected verdict is true or false, Elle's verdict for each of
Anomaly's other seven models is read from Elle's expected boundary
(`not` and `also-not`; the case's own model takes the expected verdict)
and compared with Anomaly's (`per_model` in the evidence):
178 of these 208 comparisons agree. Besides the cases above, the
differences are incompatible-order at read-uncommitted (Anomaly reports
an incompatible version order as a violation of every model; Elle's
boundary starts at read-committed).

## Model mapping

adya and Elle accept the same model names Anomaly uses
(`read-uncommitted`, `read-committed`, `repeatable-read`,
`snapshot-isolation`, `serializable`, `strong-session-snapshot-isolation`,
`strong-session-serializable`, `strict-serializable`), with Elle's
definitions. Each comparison passes the same name to every checker
(`adya check --model list-append -c <model> --json`; elle-cli
`--model list-append --consistency-models <model>`). Caveats:

- `repeatable-read` follows Adya's PL-2.99 in all three (G2-item
  proscribed, predicate G2 allowed), but they disagree on what an empty
  point read is. Under ADR 0011 Anomaly treats a point read that finds
  no row as a predicate read (key equals the id), so its
  anti-dependency is a predicate edge, allowed at repeatable read. adya
  and Elle treat it as an item read of the initial state, so the same
  cycle is G2-item to them. PostgreSQL's REPEATABLE READ is snapshot
  isolation, so the PostgreSQL experiments compare against
  `snapshot-isolation` and `serializable`.
- adya and Elle see no predicates, so a predicate anti-dependency can
  never reach them.
- Elle's `-process` cycles use process order; the item projection keeps
  each session as an Elle process, so they correspond to Anomaly's
  `-session` (and `-process`) classes.

adya exit status 0 is `valid`, 1 `invalid`, 2 `unknown`, anything else
`error`.

### Anomaly names

Classes are compared after mapping Elle's and adya's names to
Anomaly's (`crates/anomaly-cli/src/differential_cmp.rs`, `map_name`):

| Elle / adya | Anomaly |
| --- | --- |
| G0, G1a, G1b, G1c, G2-item, internal, incompatible-order | same name |
| G-single-item | G-single |
| G-nonadjacent-item | G-nonadjacent |
| duplicate-elements | duplicate-element |
| `X-process` | `X-session` or `X-process` (after mapping X) |
| `X-realtime` | `X-realtime` (after mapping X) |
| lost-update, dirty-update, future-read | no counterpart (Anomaly reports the cycle or nothing) |
| empty-transaction-graph, cycle-search-timeout, `*-cycle-exists` | not an anomaly (analysis notes) |

Anomaly classes without an Elle counterpart: the predicate classes
(G1a-predicate, G-single-predicate, G-nonadjacent-predicate, G2,
internal-predicate, predicate-mismatch, aggregate-mismatch) and
lifecycle-violation.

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
and Elle but cannot create one. A delete becomes an append of its
tombstone token, which no read shows. The export used for every
external checker (`convert_cmd::item_edn`) is this projection, unchanged.
With it the unmutated controls have no adya detections (see
`docs/PLANTED_BUGS.md`).

## Differential run on family D

Commands:

    scripts/gate/differential.sh          (make check)
    scripts/gate/differential.sh full     (the 10,000-history mode)

The check mode runs

    anomaly differential --count 500 --min-ops 10 --max-ops 1000 --jobs 3 --elle-skip refdb-ru --elle-timeout 300 --elle-heap 1g --elle-cycle-search-ms 1000 --elle-crosscheck 10 --out evidence/differential --name results.json evidence/differential/pg/*.jsonl

and fails if `evidence/differential/` changes. Sources: 500
reference-engine histories (`anomaly_refdb`, the five levels in turn,
seed = index, sizes log-uniform from 10 to 1,000 operations by a fixed
hash of the index) and the nine committed local PostgreSQL histories in
`evidence/differential/pg/`. Each history is checked by Anomaly, adya
and Elle against all eight models, so each checker has
4072 comparisons. Histories checked: 509,
112196 operations in all, median 118, 90th percentile
626, largest 998.

Two choices keep the check mode deterministic and short; the full mode
has neither:

- Elle's cycle search is bounded by wall-clock time per strongly
  connected component (`--cycle-search-timeout`; elle-cli's default,
  1,000 ms, is used). On the read-uncommitted engine histories, whose
  dependency graphs are dense, whether a search finishes inside that
  bound depends on host load, at any bound tried, so the verdict did.
  The check mode therefore does not run Elle on the `refdb-ru` source
  (`--elle-skip refdb-ru`; those 800 Elle comparisons are `not run`);
  adya still checks them. The full mode runs Elle on every source and
  records the cycle-search timeouts.
- Sizes are capped at 1,000 operations in the check mode to stay near
  the time budget on a loaded host; the full mode covers 10 to 5,000.

Results (`evidence/differential/results.json`; per model and source in
`rows`):

| Measure | adya | Elle |
| --- | --- | --- |
| agree | 3951 | 3158 |
| anomaly only | 0 | 0 |
| other only | 61 | 54 |
| unknown | 60 | 60 |
| timeout | 0 | 0 |
| out of memory | 0 | 0 |
| error | 0 | 0 |
| not run | 0 | 800 |
| classes shared | 1189 | 589 |
| classes disjoint | 226 | 192 |

"anomaly only" counts comparisons where Anomaly reports a violation and
the other checker reports the model satisfied; it is 0 for both
checkers. "classes shared" and "classes disjoint" split the agreements
where both report a violation by whether they name a common anomaly
class after the mapping above.

Disagreements and verdicts without agreement, by category (every one
is classified automatically; none is unclassified, so no history is
kept under `evidence/differential/histories/`):

| Category | Checker | Model | Comparisons |
| --- | --- | --- | --- |
| elle-behaviour: unknown | adya | read-committed | 10 |
| elle-behaviour: unknown | adya | read-uncommitted | 10 |
| elle-behaviour: unknown | adya | repeatable-read | 10 |
| elle-behaviour: unknown | adya | serializable | 10 |
| elle-behaviour: unknown | adya | snapshot-isolation | 10 |
| elle-behaviour: unknown | adya | strict-serializable | 2 |
| elle-behaviour: unknown | adya | strong-session-serializable | 4 |
| elle-behaviour: unknown | adya | strong-session-snapshot-isolation | 4 |
| elle-behaviour: unknown | elle | read-committed | 10 |
| elle-behaviour: unknown | elle | read-uncommitted | 10 |
| elle-behaviour: unknown | elle | repeatable-read | 10 |
| elle-behaviour: unknown | elle | serializable | 10 |
| elle-behaviour: unknown | elle | snapshot-isolation | 10 |
| elle-behaviour: unknown | elle | strict-serializable | 2 |
| elle-behaviour: unknown | elle | strong-session-serializable | 4 |
| elle-behaviour: unknown | elle | strong-session-snapshot-isolation | 4 |
| model-mapping: empty point read (ADR 0011) | adya | repeatable-read | 61 |
| model-mapping: empty point read (ADR 0011) | elle | repeatable-read | 54 |

- **model-mapping: empty point read (ADR 0011)**: adya or Elle report a
  G2-item or G-single-item cycle at repeatable read, and Anomaly reports
  the same cycle as a predicate class (one anti-dependency comes from a
  point read that found no row; see Model mapping). Repeatable read
  allows predicate cycles, so Anomaly reports the model satisfied. At
  serializable all three agree. Elle also names `lost-update` on 2 of
  these. adya's 7 more are on `refdb-ru` histories, which Elle does not
  check in this mode.
- **elle-behaviour: unknown**: the other checker returns `unknown`
  because it found no dependency edges (`empty-transaction-graph`);
  adya follows Elle's rule here, so both report the same histories.
  Anomaly reports them consistent.

Elle cross-check: on the first 8 engine histories that Elle
checks, Elle was also run once per model; 64 of 64
derived verdicts equal the per-model runs (`elle_crosscheck`).

The full mode (10,000 histories of up to 5,000 operations) has not been
run to completion, so there is no `evidence/differential/full.json` and
no result is reported for it (`docs/STATUS.md`).

