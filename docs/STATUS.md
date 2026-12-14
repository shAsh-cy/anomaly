# Status

Updated at every gate so an interrupted session can resume from here.

## Current phase

Phase 2 integration in progress (2026-12-14).

- W5 Cloudflare Worker: integrated. 139 unit tests, 100% line coverage, 36
  of 36 wrangler dev integration cases.
- W2 checker: integrated. 73 tests plus property tests; 97.2% line
  coverage of anomaly-core and anomaly-history; a synthetic family D
  history of 100,000 operations checks in 1.9 s (release, loaded host,
  `cargo test --release -p anomaly-core --test bench -- --ignored
  --nocapture`). Split of G-nonadjacent per ADR 0009.
- W3 reference engine and workloads: integrated. Five levels, 14
  mutations, exhaustive `explore`; 98.4% line coverage.
- Open P0: cross-check of the checker against unmutated reference-engine
  runs finds false positives at read-uncommitted only (35 of 320 runs:
  `incompatible-order`, `aggregate-mismatch` caused by reads of aborted
  writers). Being fixed in the checker; the cross-check test lands with
  the fix.
- W1 oracle: integrated, including ADR 0010 (updates read the prior
  version). Soundness gate against the current checker, violations per
  model RU / RC / RR / SI / SER / SS-SI / SS-SER / strict:
  tiny (17,685 histories), deletes (2,362) and wide (985,085): 0
  everywhere; small (395,222): 2304 / 0 / 0 / 0 / 0 / 0 / 0 / 0; random
  (1,000,000): 314 / 25 / 0 / 0 / 0 / 935 / 885 / 847. All violations are
  checker defects at read-uncommitted, in session and realtime order
  edges between overlapping transactions, and in internal checks after an
  unobserved update; being fixed in the checker. C1 is not met until all
  sets reach 0.
- W4 runner, adapters, fault proxy and CLI: integrated. Line coverage of
  the four crates 91.2%. Local PostgreSQL smoke run with terminate-backend
  and proxy faults: 411 invokes (347 ok, 64 fail, 0 info). Turso child
  process with 3 SIGKILLs: 79 invokes (67 ok, 3 fail, 9 info).
- W6 UI and WASM: integrated. 106 unit tests; Playwright end-to-end suite
  passes in light and dark themes at 390, 1366 and 1440 px. WASM checker
  with the full anomaly-core: 157.4 KiB brotli (526.3 KiB raw).
- Running: W2 checker fixes, W7 evidence
  tooling (planted bugs, C2 on local PostgreSQL, adya differential,
  benchmarks).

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
  permission policy; the owner must approve it or run
  `tools/oracles/install-elle.sh` once that script exists.
- wasm-bindgen-cli: installed when the `anomaly-wasm` crate pins its
  `wasm-bindgen` version (the two must match).
- Playwright Chromium: installed with the UI workstream.

## Gate stages not yet live

Placeholders per ADR 0007, in `scripts/gate/`: differential, fuzz,
planted, bench, and the extra generated-file checks beyond the history
types. Live: integration, wasm, e2e, enumerate (bounded, wide, random),
worker, coverage.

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

All; Phase 1 has not started.
