# Status

Updated at every gate so an interrupted session can resume from here.

## Current phase

Phase 2 integration complete (2026-12-15): every workstream is on
`main`, followed by the evidence, the generated tables, the README, the
design document and the paper draft.
Phase 3 hardening in progress: fuzzing, UI review rounds, a 2-hour soak
and a fresh-clone `make full`.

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
- C1 soundness gate (2026-12-14, after ADR 0010 and 0011 and the review
  fixes; `ANOMALY_RANDOM_COUNT=1000000 cargo test --release -p
  anomaly-oracle-brute --test soundness_gate -- --ignored`, 3 min 18 s on
  the loaded host): 0 violations at every model on tiny (17,685
  histories), deletes (2,362), small (395,222), wide (985,085) and random
  (1,000,000). Checker inconsistent versus oracle inconsistent,
  read-uncommitted / repeatable read / strict serializable: tiny 12,834 of
  14,468 / 13,813 of 15,629 / 14,527 of 16,370; small 188,470 of 231,110 /
  205,900 of 238,208 / 222,498 of 253,176; wide 907,443 of 926,073 /
  923,321 of 960,369 / 951,180 of 977,573; random 47,732 of 99,685 /
  49,218 of 101,515 / 53,371 of 106,458. The gap is incompleteness,
  reported in `docs/theory/ENUMERATION.md`. The oracle cannot judge one
  read-uncommitted shape (a dirty write applied, read, then rolled back);
  see `docs/theory/SOUNDNESS.md`.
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

- C2 planted bugs (`anomaly plant --seeds 20 --budget 200`, reference
  engine): 0 false positives in unmutated controls from Anomaly and from
  adya; Elle not run. Detected at the claimed model by Anomaly / adya:
  B1 80/80 / 80/80, B2 100/100 / 100/100, B3 90/100 / 89/100, B4 0/100 /
  0/100, B5 65/80 / 61/80, B6 100/100 / 100/100, B7 1/40 / 1/40, P1 79/80
  / 77/80, P2 39/60 / 37/60, P3 10/20 / 0/20, P4 22/80 / 0/80, P5 58/60 /
  58/60, P6 0/40 / 0/40, P7 7/40 / 0/40. Missed targets: B4 and P6 are
  never detected at the claimed model (they violate other models in
  every run); B7 is detected in 1 of 40 runs; most predicted classes are
  only partly right (P3 and P5 never fire the predicted class).
- C2 headline on local PostgreSQL 19.0 (`anomaly experiment c2 --seeds
  10 --duration 30s --max-txns 100`, 120 runs): no violation of the
  claimed level from either checker; nothing at SERIALIZABLE. At
  REPEATABLE READ Anomaly rules out serializable in 31 of 40 runs, adya
  in 26; in 5 of 40 Anomaly reports predicate G2 while adya judges the
  item projection serializable (one hand-checked: write skew through a
  SUM and a FOR UPDATE predicate read). The index on `attr` makes no
  visible difference. The headline holds in a minority of runs, not in
  general.
- Differential, family D (`anomaly differential --seeds 20 --budget
  100`): 860 of 872 verdicts agree; 0 Anomaly-only; 12 adya-only (11 are
  the ADR 0011 definition of empty point reads at repeatable read; 1 is
  an Anomaly completeness gap, a read after the transaction's own
  unapplied write, which also explains all 5 planted runs where only adya
  detects). The gap is open: no checker change yet.
- C3 (`anomaly bench`, loaded host, median of 5): item checking (family
  D) is 1.74 to 1.90 times the parse floor from 1,000 to 1,000,000
  operations; adya takes 1.6 to 2.7 times as long as Anomaly (1M ops:
  41.0 s versus 17.9 s); 1,185 bytes peak per operation at 1M. Missed:
  the predicate stage is superlinear (families A and C: 4.55 and 9.56
  times the floor at 100,000 ops; exponent 1.70 and 2.22 between 10k and
  100k). A and C were not run at 1M because aggregate sums grow with the
  history. Open: no checker change yet.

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

## Gate stages not yet live

Every stage in `scripts/gate/` is live (2026-12-15), including fuzz
(`docs/FUZZING.md`). The fresh-clone `make full` run is recorded in
`docs/FINAL_REPORT.md`.

## Boundary incidents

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
