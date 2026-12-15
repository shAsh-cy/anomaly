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
- Running: W7 evidence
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
