# Cloudflare target

A Worker that runs Anomaly test transactions against D1 and a SQLite-backed
Durable Object. It implements `docs/schema/worker-contract.md`. The Rust
client lives in `crates/anomaly-adapters`.

## What the emulator proves

Everything here runs under `wrangler dev` on local workerd with simulated
bindings. Passing tests show that the Worker, its validation and the SQL it
issues behave as intended against the local simulation. They say nothing
about hosted D1 or hosted Durable Objects: replication, read replicas,
Sessions API routing, latency, failure modes and isolation behaviour of the
hosted services are not observed by these tests.

## Layout

| Path | Purpose |
| --- | --- |
| `wrangler.toml` | Local config: D1 binding `DB`, Durable Objects `STORE` (`TxnStore`) and `LIMITER` (`RateLimiter`), both with SQLite storage. No routes, no account id, `send_metrics = false`. |
| `src/index.ts` | Entry point; exports the handler and the two Durable Object classes. |
| `src/handler.ts` | Routing, auth, rate limit, body cap, validation, execution. |
| `src/validate.ts` | Strict schema validation of the request and every micro-operation. |
| `src/sql.ts`, `src/tables.ts` | Fixed parameterised statements and lazy DDL. |
| `src/d1.ts`, `src/store.ts` | The two backends. |
| `src/results.ts` | Rows to `out` values, exact BigInt sums. |
| `scripts/test-dev.sh` | Integration test against `wrangler dev`. |

## Behaviour

- `POST /v1/txn` only; anything else is 404 with an empty body.
- `Authorization: Bearer <secret>`. Both the presented token and
  `WORKER_SECRET` are hashed with SHA-256 and the digests compared in
  constant time. A missing or empty `WORKER_SECRET` rejects every request.
- Per-token rate limit in the `RateLimiter` Durable Object, keyed by the
  token digest: a token bucket with capacity and refill of
  `RATE_LIMIT_PER_SEC` (default 5). Bucket state lives in memory; an evicted
  object restarts with a full bucket.
- Order of checks: route (404), auth (401), rate limit (429), content type
  (400), declared `Content-Length` (413), body bytes actually read, capped
  at 65536 (413), JSON and schema (400), level (`unsupported`).
- Status codes: `bad-request` 400, `unauthorized` 401, `too-large` 413,
  `rate-limited` 429, `internal` 500 with `"status":"info"` (the outcome may
  be unknown). `unique-violation`, `unsupported` and `no-sentinel` are 200
  with `"status":"fail"`. Failure bodies carry `"txn":[]`.
- Validation: unknown fields are rejected at every level; `id`, `tok` are
  safe integers `>= 0`; `attr`, `lo`, `hi` are safe integers; `grp` is in
  the `i16` range; `wbit` is in `0..=4096`; `tbl` indexes `tables`; `out`
  must be `null`; `lock` is optional boolean. At most 64 tables and 256
  micro-operations. Table names must match `^anomaly_[a-z0-9_]{1,40}$` and
  appear in `TABLE_ALLOWLIST`; `anomaly_sentinel` is always allowed.
- `level` must be `"serializable"`, the only level D1 and SQLite Durable
  Objects provide; anything else is `unsupported`. `lock: true` is
  accepted and needs no extra statement, because both backends run each
  transaction with writers serialised.

### Sentinel and tables

The sentinel table `anomaly_sentinel` makes `anomaly init` a precondition
for every run (R6, contract section "Sentinel").

- An init request is one whose `txn` is exactly one `ins` of `id` 0 into
  `anomaly_sentinel`. It creates `anomaly_sentinel`, then the other tables
  it names, then inserts row 0. A repeat returns `fail` with
  `unique-violation`, which the client reads as already initialised.
- Every other request first checks `sqlite_master` for `anomaly_sentinel`.
  If it is missing the Worker returns 200
  `{"status":"fail","txn":[],"error":"no-sentinel","bookmark":null}` and
  runs nothing. The sentinel is never created by any other request.
- On `do` the check runs inside the same `transactionSync` as the
  transaction. On `d1` it is a separate query in the same session, before
  the batch: a sentinel dropped between the check and the batch is not
  detected. Nothing in this Worker drops tables, so only an outside change
  to the database could hit that window.

Once the sentinel exists, workload tables are created lazily: every
transaction starts with `CREATE TABLE IF NOT EXISTS` (and
`CREATE INDEX IF NOT EXISTS ... (attr)` for names ending in `_ix`) for each
table it names, inside the same batch or `transactionSync`. The sentinel
has the same schema as the workload tables. Schema:
`id INTEGER PRIMARY KEY, trace TEXT NOT NULL, attr INTEGER NOT NULL, w TEXT NOT NULL, grp INTEGER NOT NULL`.
`w` is the decimal text of `2^wbit`; `SUM` fetches matching `w` values and
adds them as BigInt in the Worker, `COUNT` is SQL. Traces are stored
comma-separated. `del` deletes the row.

### Backends

- `d1`: one `batch`, which D1 runs as a single transaction. `ups` is a
  single `INSERT ... ON CONFLICT (id) DO UPDATE SET trace = trace || ',' || ? RETURNING trace`.
  The batch runs in a Sessions API session,
  `withSession(bookmark ?? "first-unconstrained")`, and the response
  carries `session.getBookmark()`.
- `do`: all statements in `ctx.storage.transactionSync` on one Durable
  Object instance (`anomaly-store`). `bookmark` is ignored and returned as
  `null`.

## Running locally

From the repository root, with `node_modules` installed:

```sh
cd targets/cloudflare
printf 'WORKER_SECRET=%s\n' "$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')" > .dev.vars
WRANGLER_SEND_METRICS=false CLOUDFLARE_CF_FETCH_ENABLED=false \
  npx wrangler dev --local --ip 127.0.0.1 --port 8787
```

`.dev.vars` is git-ignored (`targets/cloudflare/.gitignore`). The two
environment variables stop wrangler from sending usage metrics and from
fetching `cf.json` from Cloudflare. Do not run `wrangler login`.

Tests:

```sh
npm run test -w targets/cloudflare       # unit tests
npm run coverage -w targets/cloudflare   # with coverage
targets/cloudflare/scripts/test-dev.sh   # integration against wrangler dev
```

`test-dev.sh` uses a temporary directory for the secret and the simulated
state, picks a free port, checks `no-sentinel` on fresh state, sends the
init request, runs the contract fixture on both backends plus
negative cases and a rate-limit burst, stops wrangler by its PID and exits
non-zero on any failure.

## Deploying (owner only; not done from this repository)

These steps contact Cloudflare and are for the owner to run by hand. No
agent or script runs them.

1. `npx wrangler login`.
2. `npx wrangler d1 create anomaly` and put the returned `database_id` in
   `wrangler.toml` in place of the zero placeholder.
3. Decide how the Worker is reached: set `workers_dev = true` or add a
   route.
4. Set `TABLE_ALLOWLIST` and `RATE_LIMIT_PER_SEC` for the run.
5. `npx wrangler secret put WORKER_SECRET` with a fresh random secret;
   store the same value in the runner's `.env`.
6. `npx wrangler deploy`.
7. Rotate the secret after the run, or delete the Worker.
