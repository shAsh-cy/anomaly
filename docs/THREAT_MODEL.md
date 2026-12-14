# Threat model

## Assets

- The owner's database credentials and Worker secret (`.env`, never tracked).
- Hosted test databases and the owner's free-tier allowances.
- Unpublished vendor findings (`findings/private/`, git-ignored).
- The integrity of reported results: a wrong verdict published as evidence
  is a harm in itself.
- Browser users' history files, which may describe their own systems.

## Actors

- A user checking a history they did not write (CLI or browser).
- An attacker who crafts a history file to crash, hang or exhaust the
  checker, or to make it report a false verdict.
- An internet client that finds the Worker URL.
- A compromised or malicious dependency.
- The owner making a mistake: committing a secret, pointing the runner at a
  production database, or exceeding a vendor's terms.

## Entry points and trust boundaries

| Entry point | Boundary | Input |
| --- | --- | --- |
| `anomaly check`, `explain`, `convert` | file to process | JSONL, Elle EDN or JSON, report JSON |
| Browser "check your own history" | file to Web Worker running WASM | same formats, up to 50 MB |
| Worker `POST /v1/txn` | internet to Worker | JSON micro-operations |
| Runner to databases | process to network | SQL built from micro-operations |
| Build and test tooling | registry to machine | crates, npm packages, release binaries |

## Mitigations

Untrusted histories:

- Parsers enforce caps on file size, line length, operations,
  micro-operations per transaction, list length and nesting
  (`anomaly_history::io::Limits`). Every limit returns an error with a line
  number, never a panic.
- The Elle JSON importer checks list lengths while it parses, with no
  intermediate `serde_json::Value`, and refuses inputs with more than one
  value per three bytes. A refused file allocates almost nothing; an
  accepted one peaks near seven times its size in the reader (measured by
  `elle::json_memory`).
- No `unsafe` in any crate; no `unwrap` or `expect` on input-derived values.
- The cycle search has a budget (time natively, steps in WASM) and reports
  `unknown` when it runs out (exit code 2).
- cargo-fuzz targets cover the JSONL parser, the EDN importer and the full
  check pipeline; crash inputs are committed to a regression corpus.
- The browser runs the checker in a Web Worker with a cancel button; the
  file never leaves the browser and the page makes no third-party requests.

Worker endpoint:

- Bearer secret compared in constant time; POST to one path only; body
  size cap; schema validation of every field.
- The client sends micro-operations, never SQL. Statements are fixed and
  parameterised; table names come from an allowlist.
- Per-token rate limiting in a Durable Object. No CORS headers. Errors
  carry a short code only.
- At most 64 micro-operations per transaction and no more tables than the
  allowlist holds (at most 16). A `pr` returns at most 1000 rows; a larger
  result refuses the transaction rather than truncating it.
- Daily quotas per backend, kept in Durable Object storage in one instance
  for the whole Worker: 10,000 rows written (index updates counted) and
  10,000 transactions per UTC day, charged before the transaction runs.
  Over a cap, or when the quota cannot be read, the Worker answers 429
  `quota-exhausted` and runs nothing; the runner stops the run.
- `anomaly_sentinel` is read-only for callers; the only write accepted is
  the init request's single insert of row 0.

Databases and credentials:

- The runner refuses databases without the sentinel table, hosted URLs
  without TLS, and runs when `.env` is tracked by git.
- HTTP endpoints (Worker, libSQL) are parsed once with the same WHATWG
  parser reqwest uses, and that parsed URL is what reqwest connects to,
  so a URL cannot look local to the check and remote to the client (for
  example `http://evil.example\@127.0.0.1`). Plain http is allowed only for
  a loopback host; userinfo, queries, fragments and redirects are
  refused. Response bodies are read in chunks and refused past 8 MiB.
- A PostgreSQL endpoint is local only if every `host` and every
  `hostaddr` is loopback or a Unix socket; tokio-postgres connects to
  `hostaddr` when one is set.
- The local PostgreSQL clusters used by tests and local runs authenticate
  TCP connections with SCRAM against a generated password kept in a 0600
  file beside the data directory (in the git-ignored `.local-data/`), use
  peer authentication on a 0700 socket, and are upgraded in place if they
  were created with `trust`.
- Connection strings and tokens are never logged; histories contain no
  credentials (adapter errors are reduced to the driver's error code and
  message before recording).
- Budgets per hosted target are enforced in code. The ledger lives in one
  directory per user (`$XDG_STATE_HOME/anomaly/budget`, else
  `~/.local/state/anomaly/budget`), so worktrees and working directories
  share it, and a run holds `<target>.lock` for its whole duration, so
  two runs cannot each spend the full budget; `max_tps` is therefore a
  rate per target. Each insert reserves its cleanup delete before it is
  sent, so cleanup never takes a run past the limit.
- `.env` and `findings/private/` are git-ignored; gitleaks runs in the
  pre-commit hook; `.env.example` holds placeholders only.

Supply chain:

- Lockfiles committed; `cargo deny` (licences, advisories, sources) and
  `npm audit --omit=dev` run in `make check`; npm install scripts are
  approved per package.

Web:

- Strict Content Security Policy: no inline scripts, `wasm-unsafe-eval`
  only, `connect-src 'self'`. No analytics.

## Residual risk

- A checker logic error that produces a false positive is not prevented by
  input hardening. It is addressed by the brute-force soundness gate
  (`docs/theory/ENUMERATION.md`), which covers small scopes only.
- Release binaries for gitleaks, binaryen and the JDK are verified by TLS
  only, not by signature.
- Rate limiting in the Worker bounds abuse per token, not per address; a
  leaked secret allows load up to the daily quotas until it is rotated.
- Unauthenticated requests are not rate limited by the Worker. Each one
  still counts as a Worker request against the free allowance. A
  deployment needs a Cloudflare WAF rate-limiting rule on its route
  (`targets/cloudflare/README.md`, "WAF rate-limit rule"); `workers.dev`
  hostnames cannot carry one.
- Every admitted transaction costs two or three Durable Object requests
  (limiter, quota, and the store for `do`). The per-second limit allows
  more limiter calls in a day than the Durable Object free allowance; the
  daily transaction quota is what bounds them.
- `agg` with `sum` reads every matching row; it has no row cap. The table
  sizes the workload creates bound it in practice.
- A stale budget lock is taken over only on Linux, where the holder's pid
  can be checked in `/proc`; elsewhere the runner refuses and names the
  file to remove. A reused pid makes a stale lock look live (a refusal,
  never an overrun).
- The local cluster's password is readable by its owner, which is the
  same user that runs the tests; root can read it as well.
