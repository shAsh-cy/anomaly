# Final report

Build of Anomaly from `BUILD_PROMPT.md`, 2026-12-14 to 2026-12-15, on a
shared host (6 CPUs, 11 GiB RAM, load average mostly 15 to 30). Every
number below comes from a committed evidence file or a recorded command;
`docs/STATUS.md` has the same figures with their commands, and every
missed target is listed there.

## Run

<!-- run:begin -->
- Commits: 161 on `main`, including this report (first 2026-12-14
  18:43 UTC, linear history, nothing pushed).
- Wall time: about 12 hours from the first commit to the fresh-clone
  run, with workstreams W1 to W7 built in parallel.
- Fresh clone: `git clone` of `main` at 757620f into an empty
  directory, then `make full`: exit 0 in 5,245 s (87 min) on the loaded
  host. Every stage ran: rustfmt, clippy, unit tests, `npm ci`, ESLint,
  tsc, Vitest, integration against local PostgreSQL, SQLite and Turso,
  WASM build, bounded enumeration, differential, coverage, jscpd, cargo
  deny, npm audit, generated files, Playwright (168 tests), wide
  enumeration, one million random histories, fuzz smoke (60 s per target,
  5 targets, no finding), planted bugs (small), bench smoke and Worker
  tests (`wrangler dev`, 39 cases).
- Earlier fresh-clone attempts failed, and each failure was fixed: Node
  dependencies were not installed; a PostgreSQL port was held by another
  checkout's test cluster (twice, environmental); the UI rejected a
  checker class; fuzz smoke found the second read-uncommitted P0.
<!-- run:end -->

## Soundness (C1)

Brute-force oracle against the checker at all eight models
(`docs/theory/ENUMERATION.md`; `evidence/enumeration/*.json`; gate:
`scripts/gate/enumerate.sh`, run by `make full`).

| Set | Histories | Violations | Oracle too large | Completeness at strict serializable |
| --- | --- | --- | --- | --- |
| tiny | 17,685 | 0 | 0 | 90.7% (family C) |
| deletes | 2,362 | 0 | 0 | 98.0% |
| small | 395,222 | 0 | 0 | 87.5% |
| wide | 985,085 | 0 | 0 | 98.1% |
| random | 1,000,000 | 0 | 0 | A 50.0%, B 50.4%, C 50.0%, D 50.4%, E 49.2% |

Total 2,400,354 histories, 0 violations. Bounds reached are recorded per
preset in `docs/theory/ENUMERATION.md` (transactions, rows, operations per
transaction and the oracle's work budget). Completeness is the share of
oracle-inconsistent histories the checker also reports; the checker is
incomplete by design outside the designed workloads (bounded ranges in
family C, random histories that break the workload's invariants).

Soundness bugs found during the build, each fixed with a regression test
and, where the rule changed, an ADR:

- Read-uncommitted false positives found by the reference-engine
  cross-check (2026-12-14): `crates/anomaly-core/tests/refdb_crosscheck.rs`.
- An aggregate over a row with a dirty read reported as
  `aggregate-mismatch` under every model (independent soundness review).
- Two semantic choices shared by checker and oracle, invisible to the
  gate: empty point reads and session order (ADR 0011).
- Fuzzing P0 1: an uncommitted insert assumed applied (`lifecycle-violation`
  at read-uncommitted): `fuzz/regressions/p0-uncommitted-insert-lifecycle.jsonl`,
  `fuzz/regressions/p0-info-insert-lifecycle.jsonl`. No completeness cost.
- Fuzzing P0 2, found by the fuzz smoke stage of a fresh-clone
  `make full`: `internal` assumed no other write between a transaction's
  own writes: `fuzz/regressions/p0-upsert-chain-read-uncommitted.jsonl`.
  Completeness cost (ADR 0012): small 88.3% to 87.5%, random 0.1 to 0.2
  points per family.

## Planted bugs (C2)

`anomaly plant --seeds 20 --budget 200` on the reference engine
(`docs/PLANTED_BUGS.md`, `evidence/planted/results.json`). Detection at the
model the engine level claims. Elle was not run (see Open items).

| Bug | Claimed model | Anomaly | adya | Classes fired (Anomaly) |
| --- | --- | --- | --- | --- |
| B1 | snapshot isolation | 80/80 | 80/80 | G-single, G-nonadjacent and their predicate forms |
| B2 | read committed | 100/100 | 100/100 | G1a, G1a-predicate, G1b, G1c |
| B3 | snapshot isolation | 92/100 | 89/100 | G-single, G-single-predicate, G-nonadjacent-predicate |
| B4 | snapshot isolation | 0/100 | 0/100 | none |
| B5 | serializable | 66/80 | 61/80 | G2, G2-item |
| B6 | read committed | 100/100 | 100/100 | G1a, G1a-predicate |
| B7 | snapshot isolation | 1/40 | 1/40 | G-nonadjacent |
| P1 | serializable | 79/80 | 77/80 | G2, G2-item |
| P2 | snapshot isolation | 41/60 | 37/60 | G-single, G-single-predicate, G-nonadjacent, G-nonadjacent-predicate, internal-predicate |
| P3 | snapshot isolation | 10/20 | 10/20 | G1b |
| P4 | snapshot isolation | 22/80 | 0/80 | predicate-mismatch, internal-predicate |
| P5 | read committed | 58/60 | 58/60 | incompatible-order, aggregate-mismatch, G1c, lifecycle-violation, internal, G1a-predicate |
| P6 | read committed | 0/40 | 0/40 | none |
| P7 | snapshot isolation | 7/40 | 0/40 | G-single-predicate, internal-predicate |

Anomaly detects 12 of 14 bugs at least once, adya 10 of 14. Unmutated
controls: 0 detections from either checker. No run is detected by adya
alone; 43 runs are detected by Anomaly alone (P4 22, P7 7, B5 5, P2 4,
B3 3, P1 2).

Wrong predictions (the predicted class did not fire in every detecting
run), from `docs/PLANTED_BUGS.md`:

- B3 predicted G-single: 82 of 92. B5 predicted G2-item: 45 of 66.
  P1 predicted G2: 56 of 79. P2 predicted internal-predicate or
  G-single-predicate: 26 of 41. P4 predicted predicate-mismatch or
  G-single-predicate: 20 of 22. P7 predicted aggregate-mismatch or
  internal-predicate: 2 of 7.
- P3 predicted G1a-predicate or predicate-mismatch: 0 of 10 (G1b fired).
  P5 predicted duplicate-element or G-single: 0 of 58.
- B4 (predicted G-single-realtime) and P6 (predicted G-single) are never
  detected at the claimed model; they violate other models in every run.
  B7 is detected in 1 of 40 runs.

## C2 headline: local PostgreSQL 19.0

`anomaly experiment c2 --seeds 10 --duration 30s --max-txns 100`, 120 runs
(`docs/FIELD_STUDY.md`, `evidence/c2/results.json`). Runs are not
deterministic; this is the latest of three runs of the same command.

| Level | Variant | Family A: Anomaly / adya not serializable | Family C: Anomaly / adya not serializable | Headline runs (A + C) |
| --- | --- | --- | --- | --- |
| READ COMMITTED | indexed | 10 / 10 | 10 / 10 | 0 |
| READ COMMITTED | unindexed | 10 / 10 | 10 / 10 | 0 |
| REPEATABLE READ | indexed | 9 / 8 | 8 / 6 | 1 + 2 |
| REPEATABLE READ | unindexed | 9 / 8 | 8 / 7 | 1 + 1 |
| SERIALIZABLE | indexed | 0 / 0 | 0 / 0 | 0 |
| SERIALIZABLE | unindexed | 0 / 0 | 0 / 0 | 0 |

Neither checker reports a violation of the claimed level in any run. At
REPEATABLE READ, Anomaly reports a predicate G2 that adya, given the item
projection, judges serializable in 5 of 40 runs; one is checked by hand in
`docs/FIELD_STUDY.md`. This is behaviour PostgreSQL documents for
REPEATABLE READ, not a PostgreSQL bug. The index on `attr` makes no visible
difference at this sample size. Earlier runs of the same command gave 5
and 2 headline runs.

## Elle and adya agreement

Elle (elle-cli) was not run: building it was refused by the session's
permission policy, and every Elle column says "not run". The differential
uses adya 0.1.0 (`docs/ORACLES.md`, `evidence/differential/results.json`):
family D, 9 PostgreSQL histories and 100 reference-engine histories, each
against eight models: 861 of 872 comparisons agree. All 11 disagreements
are adya-only at repeatable read (reference engine snapshot isolation seeds
1, 2, 3, 4, 5, 7, 9, 16 and 17; PostgreSQL REPEATABLE READ seeds 0 and 2):
each cycle runs through a read of a key's empty initial state, which
Anomaly treats as a predicate read (ADR 0011, a predicate G2 that
repeatable read allows) and adya as an item read (G2-item). Anomaly
reports a G2 at serializable in each of the 11. An earlier completeness
gap (a read after the transaction's own unapplied write) was fixed.

## Benchmarks (C3)

`docs/BENCHMARKS.md`, `evidence/bench/*.json`, `evidence/ui/perf.json`;
median of 5 on the loaded host.

| Target | Measured | Status |
| --- | --- | --- |
| Item checking (family D) near the parse floor | 1.68 to 1.94 times the floor from 1,000 to 1,000,000 ops; 1M ops in 26.7 s | met |
| Against adya, family D, 1M ops | adya 30.2 s, 1.13 times Anomaly | reported |
| Against Elle | not run | missed (Elle not built) |
| Predicate checking (A, C) | at about 114,000 ops: total 1.98 and 2.07 times the floor, predicate stage 0.22 and 0.21; stage growth exponents 1.06 to 1.23 | met |
| Families A and C at 1M ops | not run: aggregate sums grow quadratically with history length | missed |
| Peak memory | 1,185 bytes per operation at 1M ops | reported |
| WASM within 3 times native | 17.02 on a 402-op history; 2.29 at 11,310 ops; 1.58 at 100,000 ops | missed on the small history |
| WASM size after wasm-opt | 169,389 bytes brotli | reported (no numeric target) |
| Initial JavaScript under 90 KB gzip | 24,335 bytes | met |
| First rendered demo scenario under 1.0 s, 4x CPU throttling | 847 ms median (720 to 1170) | met on the median; 1 of 5 runs over |
| Timeline at 60 fps for 20,000 ops | the timeline draws only the witness cycle; on a 20,400-op history 59.9 fps, 0.4% of frames over 25 ms | missed |

Soak (`scripts/soak.sh 40`, three 40-minute segments, each history
checked whole): PostgreSQL REPEATABLE READ with faults, 616,081
transactions, consistent with snapshot isolation; PostgreSQL SERIALIZABLE
with faults, 763,349 transactions, consistent under all eight models;
Turso MVCC, 301,192 transactions, consistent with snapshot isolation. Peak
RSS 0.89 to 1.24 GB; `runs/` peaked at 961 MB, within the 2 GB cap.

## Bugs found in unmutated code

In the engines tested (PostgreSQL 19.0, SQLite, the Turso engine with and
without MVCC): none. Every reported anomaly is allowed by the engine's
documented level. Replayable examples: `evidence/c2/histories/*.jsonl`
(PostgreSQL REPEATABLE READ write skew through predicates).

In this repository, beyond the soundness bugs above (each in
`docs/WHAT_I_GOT_WRONG.md`):

- The UI rejected reports containing `G-nonadjacent-predicate` (a
  validator list missed a class); found by Playwright in a fresh-clone
  `make full`. Closed sets are now checked for exhaustiveness at compile
  time.
- A run could grow its history past the retention cap (18.7 GB in a
  family A soak); a run now stops at the cap.
- `anomaly run` applied the untrusted-input size limit to its own history.
- The oracle's work budget did not bound its running time (found by
  fuzzing; `crates/anomaly-oracle-brute/tests/oracle_budget.rs`).
- The predicate stage was superlinear (exponents 1.70 and 2.22); fixed.
- A fresh clone could not run the gates: Node dependencies were never
  installed (now `make node-deps`).

## Novelty risk

A limited search (2026-12-14) found no polynomial, search-free,
black-box predicate inference from a designed workload. Troubadour, Emme
and Enne, and AWDIT could not be read in full (`docs/RELATED_WORK.md`).
The claim is kept narrow: the predicate rules are exact only for the
designed workloads and sound but incomplete for bounded ranges, and
soundness is validated within the oracle's bounds and argued beyond them
(`docs/theory/SOUNDNESS.md`).

## Open items

Unexercised paths (`docs/STATUS.md`, "Unexercised paths"): D1 Sessions
API replica routing and hosted D1 and Durable Objects behaviour; Neon over
TLS and its pooler and replica endpoints (tested against the local
cluster); Turso Cloud (tested against an in-test server); vendor metering
(the budget ledger uses the adapters' cost model); Turso MVCC with plain
`BEGIN`.

Unfinished: all P1 and P2 items, among them the PolySI, AWDIT and Plume
comparisons; a read-committed-and-up variant of the old `internal` rule
to recover the ADR 0012 completeness loss; the timeline for whole
histories; WASM start-up cost on small histories.

Owner steps:

1. Elle: run `tools/oracles/install-elle.sh` (downloads and builds
   elle-cli), set `ANOMALY_ELLE_JAR`, then `scripts/gen/evidence.sh all`
   to fill every Elle column.
2. Wrangler telemetry: run `npx wrangler telemetry disable` once (a first
   `wrangler dev` run enabled it; `docs/STATUS.md`, Boundary incidents).
3. `SECURITY.md`: replace `OWNER_CONTACT_PLACEHOLDER` with a contact.
4. Hosted audit, following `docs/RUNBOOK_AUDIT.md` and
   `docs/AUDIT_POLICY.md`: create the accounts, put credentials in `.env`
   (git-ignored), `anomaly init --target <name>` to create the sentinel,
   then `anomaly run` per target within the budgets enforced in code;
   vendor results go only to `findings/private/`. For the Worker targets,
   deploy `targets/cloudflare` yourself and add the WAF rate rule
   described in `docs/THREAT_MODEL.md`.
