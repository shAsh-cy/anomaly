# Status

Updated at every gate so an interrupted session can resume from here.

## Current phase

Phase 0 (contracts) complete. Next: Phase 1 workstreams.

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
enumerate (bounded, wide, random), differential, e2e, fuzz, planted, bench,
worker, and the extra generated-file checks beyond the history types.

## Novelty risk

None recorded yet.

## Unexercised paths

None yet (no production paths exist).

## Unfinished P1 and P2 items

All; Phase 1 has not started.
