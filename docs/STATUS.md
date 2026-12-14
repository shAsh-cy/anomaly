# Status

Updated at every gate so an interrupted session can resume from here.

## Current phase

Phase 1 running: W1 oracle, W2 checker, W3 reference engine, W4 runner,
W6 UI in worktrees. W5 (Cloudflare Worker) integrated on 2026-12-14:
133 unit tests, 100% line coverage, 24 of 24 wrangler dev integration
cases. W7 (evidence tooling) starts after W2 and W3 land.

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

Placeholders per ADR 0007, in `scripts/gate/`: integration, wasm,
enumerate (bounded, wide, random), differential, e2e, fuzz, planted, bench, and the extra generated-file checks beyond the history types.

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
- Worker contract has no sentinel check or teardown; tables are created
  lazily and persist between runs.

## Unfinished P1 and P2 items

All; Phase 1 has not started.
