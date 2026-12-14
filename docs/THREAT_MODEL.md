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

Databases and credentials:

- The runner refuses databases without the sentinel table, hosted URLs
  without TLS, and runs when `.env` is tracked by git.
- Connection strings and tokens are never logged; histories contain no
  credentials (adapter errors are reduced to the driver's error code and
  message before recording).
- Budgets per hosted target are enforced in code.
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
  leaked secret allows load up to the limit until it is rotated.
