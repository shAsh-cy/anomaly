# Status

Updated at every gate so an interrupted session can resume from here.

## Fix 1 paused (2026-12-24)

Fix 1 stopped part way. `main` holds the first build plus Phase A. No
Phase B branch is merged.

### Phases

- Phase A: done, on `main` (preflight, incident fixes, history format 2,
  group rotation in the generator).
- Phase B: work committed on five branches, none merged. Whether each
  item of its brief is complete was not checked at the pause.
- Phase C: not started (integration, evidence, experiments, planted
  table, benchmarks, UI review, public-text review, fresh-clone `make
  full`, `docs/FIX_REPORT_1.md`).

### Unmerged Phase B branches

Commits are counted from the merge base with `main`.

| Item | Local branch | Push name | Tip | Commits | Content |
| --- | --- | --- | --- | --- | --- |
| X1 | `worktree-agent-ad7d6521e57622749` | `wip/fix1-x1` | fa9def7 | 3 | Elle built at a pinned commit, run in long-lived JVMs, reference corpus and differential; the tip is an unverified WIP commit |
| X2 | `worktree-agent-a99d29f7ab603c7e4` | `wip/fix1-x2` | 9aabb53 | 9 | Checker soundness fixes (ADR 0015 to 0017), syntactic gate set, `oracle_diff` fuzz target, completeness by cause |
| X3 | `worktree-agent-a569fe065fdb0c158` | `wip/fix1-x3` | e013eb7 | 8 | Skew workload profile for C2, weights in the adapters, decisions for planted bugs B4 and B7 |
| X4 | `worktree-agent-a878604254db1646a` | `wip/fix1-x4` | b85f06e | 5 | WASM start-up measured apart from check time, whole-history overview strip |
| X5 | `worktree-agent-a21234ea287edc62a` | `wip/fix1-x5` | cc73f51 | 4 | Benchmarks behind a quiet-host guard, host load in the report, soak process cleanup |

### Open P0 on `main`: false positives fixed only on X2

The soundness review of 2026-12-15 found false positives that are fixed
on X2 (ADR 0015 and 0016) and still present on `main`. At the pause the
`main` checker at cee750a was run on the review histories
(`fuzz/regressions/review-*.jsonl` on X2; `anomaly check FILE`):

| History | `main` reports | Correct, per X2's tests |
| --- | --- | --- |
| `review-sum-bit-of-another-group` | inconsistent at all eight models | consistent at all eight |
| `review-sum-shared-weight-carry` | inconsistent at all eight models | consistent at all eight |
| `review-sum-popcount-with-shared-weights` | inconsistent from snapshot isolation up | consistent at all eight |
| `review-sum-dirty-insert-of-another-group` | inconsistent at all eight models | consistent at read-uncommitted |
| `review-dirty-insert-of-another-group` | inconsistent at all eight models | consistent at read-uncommitted |

The 0 violations of the C1 gate hold for the sets it enumerates, which
do not contain these shapes. Until X2 is merged, do not rely on an
`aggregate-mismatch`, `predicate-mismatch` or `internal-predicate`
finding from `main` without checking the history by hand.

### Where the published numbers come from

The evidence and the README numbers come from the first build at 757620f,
the commit whose fresh clone passed `make full`. Since then only the
format version in the header line of 24 history files under `evidence/`
changed (1 to 2, commit 6fc75f5); no figure was regenerated. They do not
describe Phase A or any Phase B branch. The new evidence files on X1 are
unverified and must not be quoted.

### State at the pause

- `make check` on `main` at cee750a: exit 0 in 12 min 45 s (2026-12-23
  19:22:54 to 19:35:39 UTC, load average 7 to 13 on 6 CPUs from other
  work on the host). The commits after it change only `SECURITY.md` and
  this file. The differential stage on `main` compares with adya only.
- `make full` was not run, and no gate was run on the branches at the
  pause.
- History audit (commit messages, tracked files, `gitleaks git`) passed
  on `main` and on all five branches.
- No agent, background shell, test cluster, wrangler or workerd process
  of this project was running, before or after `make check`.
- Nothing was pushed.

### Resume steps

1. Read this section, then `FIX_PROMPT_1.md` sections 3 to 5. Run
   `scripts/procs-check.sh` and `make check` on `main`.
2. X1, in its worktree under `.claude/worktrees/` (or a checkout of
   `wip/fix1-x1`): `git rm -r evidence/differential/.scratch` (left by an
   interrupted run) and ignore that directory. Run `tools/oracles/install-elle.sh`
   (the jar is already in `~/.local/opt/elle-cli/`), then `make check`.
   Regenerate `evidence/oracles/elle-reference.json` and
   `evidence/differential/results.json`, check the disagreements in
   `docs/ORACLES.md`, and replace the WIP commit with reviewed commits.
3. Check each branch against its items in `FIX_PROMPT_1.md` section 3 and
   finish what is missing. X2 comes first: it closes the P0 above.
4. Integrate in the order X2, X3, X1, X5, X4: rebase the branch on
   `main`, fast-forward `main`, run `make check`, then take the next one.
   A trial merge in this order on 2026-12-23 conflicted only at X5, in
   `crates/anomaly-cli/src/cli.rs` and `crates/anomaly-cli/src/main.rs`.
   X1, X2 and X5 start at 4bd100a, before the last three commits of
   Phase A.
5. With every agent stopped and the host quiet (the guard on X5 waits for
   a 1-minute load below 1.0): `scripts/gen/evidence.sh all` (includes
   the planted-bug table and C2 with both profiles), then
   `scripts/gate/bench.sh full` and `make bench-ui`.
6. UI review round, public-text review, `make full` in a fresh clone, then
   `docs/FIX_REPORT_1.md` and this file.

## Fix 1 (2026-12-15, paused 2026-12-24)

First fix iteration. Goals G1 to G9: Elle as a working oracle, a
soundness gate that would have caught both fuzzing bugs, completeness by
cause, a targeted PostgreSQL workload, bounded aggregate weights,
benchmarks on a quiet host, WASM start-up separated from check time, a
whole-history timeline, decisions for undetected planted bugs, and fixes
for the incidents below.

### Fix 1 preflight (2026-12-15)

- Documents read and checked against the iteration's brief. One
  difference: the first build ended at 8f0f08b (the final report), one
  commit after 757620f, the commit the fresh clone tested. Every other
  statement matched the repository.
- Leftover processes: none inside this repository or a temporary clone,
  and no running cluster under `.local-data`; nothing stopped. Twelve
  stale agent worktrees under `.claude/worktrees/` (clean, every branch
  merged into `main`) were removed with `git worktree remove` (22 GB);
  their branches are kept. An unrelated job of another user session on
  the host (a soak with three workers) keeps the load average near 15 to
  20; it was left alone.
- Wrangler telemetry: `npx wrangler telemetry disable`, then `npx
  wrangler telemetry status` reports disabled
  (`~/.config/.wrangler/metrics.json`, `permission.enabled: false`).
- History audit: no `Co-Authored-By`, "Generated with" or AI mention in
  any commit; none of `.claude/`, `CLAUDE.md`, `OWNER_GUIDE.md`,
  `BUILD_PROMPT.md`, `FIX_PROMPT_1.md`, `.env`, `findings/` tracked;
  `gitleaks git .` found no leaks in 169 commits. `FIX_PROMPT_1.md` was
  already in `.git/info/exclude`.
- Toolchain: PostgreSQL 19.0 (`ANOMALY_PG_BIN`), rustc 1.100.1, Node
  26.14.0, Playwright 1.66.0, Temurin 21.0.13.1, Leiningen 2.13.1;
  Clojars, Maven Central and GitHub reachable.
- Baseline `make check` on 8f0f08b: exit 0 in 11 min 46 s (loaded
  host). It left both PostgreSQL test clusters running, the incident
  fixed below.

### Fix 1 phases

- Phase A (lead, 2026-12-15): preflight, incident fixes, history format 2
  (ADR 0013), group rotation in the generator. `make check` green after
  it (10 min 45 s, loaded host).
- Phase B (started 2026-12-15 21:15 UTC): X1 Elle, X2 soundness and
  completeness, X3 workloads and engines, X4 UI, X5 benchmark harness, in
  separate worktrees; an independent read-only soundness reviewer reports
  to X2 through the lead.
- Phase C: integration in the order X2, X3, X1, X5, X4; evidence,
  experiments, planted table and benchmarks in one quiet sequence; UI
  review; public-text review; fresh-clone `make full`.

### Fix 1 incident fixes (Phase A)

- PostgreSQL ports per checkout (ADR 0014): port derived from the
  checkout path into 55000 to 59999, probed, recorded in
  `.local-data/pg/<name>.port`; the port of a running cluster is read from
  its own `postmaster.pid`; data directories outside the checkout are
  refused. Test: `crates/anomaly-adapters/tests/pg_checkouts.rs` (two
  checkouts at once, a forged lock file, an outside data directory).
- Wrangler: `scripts/lib/wrangler.sh` is the only way wrangler runs;
  telemetry off, `login`, `deploy`, `publish` and other account commands
  refused. Test: `scripts/tests/wrangler-guard.sh` (in `make check`).
- Background processes: `scripts/lib/procs.sh` registers and stops
  started processes and their children on exit, failure and signals;
  gate stages and `scripts/gen/evidence.sh` stop the clusters they
  start (`scripts/lib/pg.sh`). Test: `scripts/tests/procs-cleanup.sh`.
  `scripts/procs-check.sh` lists anything left.

## Current phase

Phase 2 integration complete (2026-12-15): every workstream is on
`main`, followed by the evidence, the generated tables, the README, the
design document and the paper draft.
Phase 3 hardening complete (2026-12-15): fuzzing (two P0s found and
fixed), three UI review rounds, a 2-hour soak, and a fresh-clone `make
full` that passes (exit 0, 87 min; `docs/FINAL_REPORT.md`). Open: the
items under Unexercised paths and Unfinished P1 and P2 items below, Elle
(not built), and the owner steps in `docs/FINAL_REPORT.md`.

Test counts, coverage percentages, sizes and timings in this section and
in the review notes were read from command output during integration
(`cargo test`, `cargo llvm-cov`, `npx vitest run --coverage`,
`web/scripts/build-wasm.sh`, `scripts/gate/*.sh`) and are not saved
files; re-run the command to reproduce them. Evidence numbers (C1 to C3)
come from `evidence/`.

- W5 Cloudflare Worker: integrated. 139 unit tests, 100% line coverage, 36
  of 36 wrangler dev integration cases.
- W2 checker: integrated. 73 tests plus property tests; 97.2% line
  coverage of anomaly-core and anomaly-history; a synthetic family D
  history of 100,000 operations checks in 1.9 s (release, loaded host,
  `cargo test --release -p anomaly-core --test bench -- --ignored
  --nocapture`). Split of G-nonadjacent per ADR 0009.
- W3 reference engine and workloads: integrated. Five levels, 14
  mutations, exhaustive `explore`; 98.4% line coverage.
- Closed P0 (2026-12-14): false positives at read-uncommitted found by
  the reference-engine cross-check. Fixed in the checker; the cross-check
  (`cargo test --release -p anomaly-core --test refdb_crosscheck --
  --include-ignored`, 8 and 100 seeds) now passes.
- W1 oracle: integrated, including ADR 0010 (updates read the prior
  version).
- C1 soundness gate (2026-12-15, after both fuzzing fixes (ADR 0012) and
  the oracle work budget; `ANOMALY_RANDOM_COUNT=1000000 cargo test --release -p
  anomaly-oracle-brute --test soundness_gate -- --ignored`): 0 violations
  at every model on tiny (17,685 histories), deletes (2,362), small (395,222), wide (985,085) and random (1,000,000).
  Checker inconsistent versus oracle inconsistent, read-uncommitted /
  repeatable read / strict serializable: tiny 12,834 of 14,468 / 13,916 of 15,629 / 14,842 of 16,370; small 184,744 of 231,110 / 203,674 of 238,208 / 221,526 of 253,176; wide 907,443 of 926,073 / 925,031 of 960,369 / 958,528 of 977,573; random 47,564 of 99,685 / 49,055 of 101,515 / 53,224 of 106,458. The gap is
  incompleteness, reported in `docs/theory/ENUMERATION.md`. The oracle
  cannot judge one read-uncommitted shape (a dirty write applied, read,
  then rolled back); see `docs/theory/SOUNDNESS.md`.
- W4 runner, adapters, fault proxy and CLI: integrated. Line coverage of
  the four crates 91.2%. Local PostgreSQL smoke run with terminate-backend
  and proxy faults: 411 invokes (347 ok, 64 fail, 0 info). Turso child
  process with 3 SIGKILLs: 79 invokes (67 ok, 3 fail, 9 info).
- W6 UI and WASM: integrated. 106 unit tests; Playwright end-to-end suite
  passes in light and dark themes at 390, 1366 and 1440 px. WASM checker
  with the full anomaly-core: 157.4 KiB brotli (526.3 KiB raw).
- W2 checker fixes: integrated.

## Preflight (2026-12-14)

| Tool | Version | Source |
| --- | --- | --- |
| git | 2.43.0 | system |
| make | 4.3 | system |
| cc | gcc 13.3.0 | system |
| curl, tar | 8.5.0, 1.35 | system |
| unzip | 6.00 | `apt-get download` and `dpkg -x` into `~/.local/bin` (no root) |
| node, npm | 26.14.0, 11.21.3 | nvm |
| rustc, cargo | 1.100.1 | rustup, `--no-modify-path`; nightly installed for cargo-fuzz |
| cargo-llvm-cov | 0.9.4 | `cargo install --locked` |
| cargo-deny | 0.22.3 | `cargo install --locked` |
| cargo-fuzz | 0.13.2 | `cargo +nightly install --locked` |
| adya | 0.1.0 | `cargo install --locked adya` |
| wasm-opt | binaryen 134 | release tarball in `~/.local/opt/binaryen` |
| gitleaks | 8.30.1 | release binary in `~/.local/bin` |
| Java | Temurin 21.0.13.1 | tarball in `~/.local/opt`, exposed by `tools/oracles/env.sh` |
| Leiningen | 2.13.1 | script in `~/.local/bin` |
| PostgreSQL | 19.0 | `~/.local/opt/postgres/bin` (`ANOMALY_PG_BIN`) |
| Host | 6 CPUs, 11 GiB RAM, 902 GB free | |

Network: crates.io index, npm registry, Clojars, Maven Central and GitHub
reachable. DNS lookups failed intermittently during installs; retries
succeeded.

Pending preflight items:

- elle-cli: not built. Cloning and building it was refused by the session's
  permission policy; the owner runs `tools/oracles/install-elle.sh`.
  Every Elle column says "not run" until then.

Installed after preflight: wasm-bindgen-cli 0.2.130 (matching the
`wasm-bindgen` pin in `Cargo.toml`) and Playwright Chromium.

## Evidence (2026-12-15, commands in docs/PLANTED_BUGS.md, FIELD_STUDY.md, ORACLES.md, BENCHMARKS.md)

- C1 (`docs/theory/ENUMERATION.md`): 0 violations against the
  brute-force oracle over 2,400,354 enumerated and random histories, at
  all eight models, after both fuzzing fixes. Completeness at strict
  serializable (share of oracle-inconsistent histories the checker also
  reports): tiny 90.7%, deletes 98.0%, small 87.5%, wide 98.1%, random
  49.2% to 50.4% by family. ADR 0012 cost 0.8 points on small and 0.1 to
  0.2 points per family on random.
- C2 planted bugs (`anomaly plant --seeds 20 --budget 200`, reference
  engine): 0 false positives in unmutated controls from Anomaly and from
  adya; Elle not run. Detected at the claimed model by Anomaly / adya:
  B1 80/80 / 80/80, B2 100/100 / 100/100, B3 92/100 / 89/100, B4 0/100 /
  0/100, B5 66/80 / 61/80, B6 100/100 / 100/100, B7 1/40 / 1/40, P1 79/80
  / 77/80, P2 41/60 / 37/60, P3 10/20 / 10/20, P4 22/80 / 0/80, P5 58/60 /
  58/60, P6 0/40 / 0/40, P7 7/40 / 0/40. No run is detected by adya
  alone. Missed targets: B4 and P6 are never detected at the claimed
  model (they violate other models in every run); B7 is detected in 1 of
  40 runs; most predicted classes are only partly right (P3 and P5 never
  fire the predicted class).
- C2 headline on local PostgreSQL 19.0 (`anomaly experiment c2 --seeds
  10 --duration 30s --max-txns 100`, 120 runs): no violation of the
  claimed level from either checker; nothing at SERIALIZABLE. At
  REPEATABLE READ Anomaly rules out serializable in 34 of 40 runs, adya
  in 29; in 5 of 40 Anomaly reports predicate G2 while adya judges the
  item projection serializable (one hand-checked: write skew through a
  predicate read on each side). The index on `attr` makes no visible
  difference. The headline holds in a minority of runs, not in general,
  and runs are not deterministic (an earlier run of the same command
  gave 31 and 28 of 40, with 5 and 2 headline runs).
- Differential, family D (`anomaly differential --seeds 20 --budget
  100`): 861 of 872 verdicts agree; 0 Anomaly-only; 11 adya-only, all
  the ADR 0011 definition of empty point reads at repeatable read (each
  of the 11 histories has a G2 that Anomaly reports at serializable).
- C3 (`anomaly bench`, loaded host, median of 5): item checking (family
  D) is 1.68 to 1.94 times the parse floor from 1,000 to 1,000,000
  operations (1M: 26.7 s; adya 30.2 s, 1.13 times as long); 1,185 bytes
  peak per operation at 1M. Families A and C at about 114,000 ops: 1.98
  and 2.07 times the floor, predicate stage 0.22 and 0.21 times; growth
  exponents of the predicate stage 1.06 to 1.23. Missed or open: the
  total-time exponent for family D between 100,000 and 1,000,000 is
  1.31 on a loaded host (the parse floor's is 1.15);
  A and C were not run at 1M because aggregate sums grow with the
  history.
- Browser (`make bench-ui`, `evidence/ui/perf.json`, Chromium headless,
  loaded host, median of 5): initial JavaScript 24,335 bytes gzip (target
  under 90 KB: met); WASM 169,389 bytes brotli after wasm-opt (no numeric
  target); first rendered demo scenario with 4x CPU throttling 847 ms
  (720 to 1170; target under 1.0 s: met on the median, 1 of 5 runs over).
  Missed: WASM within 3 times native, ratio 17.02 on a 402-operation
  history (2.29 at 11,310 and 1.58 at 100,000 operations); timeline at
  60 fps for 20,000 operations, because the timeline draws only the
  witness cycle's transactions (measured on a 20,400-operation history:
  59.9 fps median, 0.4% of frames over 25 ms).
- Soak (`scripts/soak.sh 40`, 2026-12-15, family D, three 40-minute
  segments, each history checked whole by `anomaly run`): PostgreSQL
  REPEATABLE READ with faults (terminate, reset, delay, timeout): 616,081
  transactions (175,597 ok, 405,550 fail, 34,934 info), consistent with
  snapshot isolation, 1,547 G2 and G2-item cycles (allowed by snapshot
  isolation), peak RSS 1.00 GB, history 336 MB. PostgreSQL SERIALIZABLE
  with the same faults: 763,349 transactions (193,582 ok), consistent
  under all eight models, peak RSS 1.24 GB, history 418 MB. Turso MVCC
  (snapshot isolation, no faults): 301,192 transactions (202,846 ok),
  consistent with snapshot isolation, 40 G2 and G2-item cycles, peak RSS
  0.89 GB, history 167 MB. `runs/` peaked at 961 MB, within the 2 GB
  retention cap; a run now stops when its history reaches the cap. An
  earlier 2-hour family A soak at SERIALIZABLE ran without error but wrote
  18.7 GB (predicate reads return every live row) and could not be checked
  whole; its first 60,000 operations were consistent.

## Fuzzing P0, second (2026-12-15, fixed)

The fuzz smoke stage of the fresh-clone `make full` found a second
false positive at read-uncommitted
(`fuzz/regressions/p0-upsert-chain-read-uncommitted.jsonl`): a
transaction upserts a row twice and its second upsert returns a trace
with another committed transaction's token between its own two tokens.
The checker reports `internal`, which rules out read-uncommitted; the
oracle finds a legal read-uncommitted schedule (the other write lands
between the two, and only the final writes are installed, so there is no
G0). Fixed (ADR 0012): `internal` now allows other transactions' tokens
between and after the transaction's own; the completeness cost is in
the C1 bullet above.

## Fuzzing P0 (2026-12-15, fixed)

The `check_structured` fuzz target found a false positive at
read-uncommitted outside the enumeration bounds: an insert by a
transaction that never committed is assumed applied, so a row whose trace
starts with another transaction's token is reported as
`lifecycle-violation` under every model, although a legal read-uncommitted
schedule exists (the uncommitted insert failed on a duplicate key). Fixed:
such a history is now G1a, as the oracle judges it; the gate counts did
not change. Also found and fixed: the oracle's completion budget did not
bound its run time on some read-uncommitted histories (no verdict
affected).

## Soundness review (independent, 2026-12-14)

- Fixed P0 at read-uncommitted: a dirty read of a row marked it broken
  and a COUNT over it was reported as `aggregate-mismatch` under every
  model. Rows with a broken version order now count as possibly matching.
- ADR 0011, implemented in the checker and the oracle: empty point reads
  are predicate reads; the strong-session models enforce session order
  only.
- Review fuzzing: 0 violations in 300,000 further random histories
  against the oracle; 0 false positives in 40,000 reference-engine
  histories across all levels and families.

## Security review (of 60ecfdc, 2026-12-14)

No critical findings. Fixed, each with a regression test:
- M1: HTTP endpoints are parsed once with the client's own URL parser;
  plain http only for loopback; no userinfo, redirects off.
- M2: a PostgreSQL endpoint is local only if every host and hostaddr is
  loopback or a socket.
- M3: one budget ledger per user (`/anomaly/budget`), held
  under a lock file for the whole run; a concurrent run is refused.
- M4: the Worker caps 64 micro-operations per request and charges daily
  quotas per row written and per transaction (10,000 each per backend),
  failing closed with 429 `quota-exhausted`; predicate reads return at
  most 1000 rows.
- Low: Elle JSON import without an intermediate tree; cleanup rows
  reserved before inserts; local PostgreSQL cluster requires a generated
  password and a 0700 socket; the Worker sentinel is read-only except the
  init request; response bodies capped at 8 MiB.

L6 fixed: a hosted run is refused unless it starts inside this repository
and git ignores `runs/` and `findings/private/`. Residual risks are
in `docs/THREAT_MODEL.md`: unauthenticated Worker traffic is bounded only
by a WAF rule the owner adds; `agg sum` has no row cap; stale-lock
takeover works on Linux only.

## Gate stages

Every stage in `scripts/gate/` is live (2026-12-15), including fuzz
(`docs/FUZZING.md`). A fresh clone at 757620f passes `make full`
(`docs/FINAL_REPORT.md`).

## Boundary incidents

- 2026-12-15, Fix 1 preflight: `npx wrangler telemetry disable` run in
  `targets/cloudflare/`; `wrangler telemetry status` reports it disabled.
  Every wrangler run now goes through `scripts/lib/wrangler.sh`.
- 2026-12-14, about 20:27 UTC: the first manual `wrangler dev` run in the
  W5 worktree started without opt-out variables, so wrangler enabled
  anonymous telemetry in `~/.config/.wrangler/metrics.json`, fetched
  `cf.json` from workers.cloudflare.com and a skills list from GitHub. No
  login, account or deploy. All later runs set `WRANGLER_SEND_METRICS=false`,
  `CLOUDFLARE_CF_FETCH_ENABLED=false` and `send_metrics = false`. Owner
  action: run `npx wrangler telemetry disable` once.

## Novelty risk

A limited search (2026-12-14) found no polynomial, search-free, black-box
predicate inference from a designed workload. Several papers (Troubadour,
Emme and Enne, AWDIT) could not be read in full; see
`docs/RELATED_WORK.md`.

## Unexercised paths

- Worker: D1 Sessions API replica routing and per-session sequential
  consistency (local simulation has one instance; bookmarks are echoed
  but not validated).
- Worker: hosted D1 and Durable Objects behaviour.
- Worker contract has no teardown; workload tables persist between runs.
  The sentinel is a precondition since 2026-12-14: only an init request
  creates it, and every other request gets `no-sentinel` without it
  (36 of 36 `wrangler dev` cases). On D1 the check is a separate query
  before the batch, so a sentinel dropped between the two is not noticed.
- Neon over TLS (rustls, `sslmode=require`): unit tests only.
- Neon pooler and replica endpoints: tested only as a second URL to the
  local cluster.
- Turso Cloud (Hrana over HTTP): tested against an in-test server backed
  by rusqlite, not libSQL.
- Hosted budget accounting: the ledger uses the adapter's cost model
  (2 rows per write; Neon 2000 milli-CU per hour plus a 300 s idle tail),
  not vendor metering.
- Turso MVCC with plain `BEGIN`: not tested, not declared.

## Unfinished P1 and P2 items

All P1 and P2 items are unfinished, among them the PolySI (P1), AWDIT
and Plume (P2) comparisons listed in `docs/ORACLES.md`.
