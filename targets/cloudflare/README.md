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
| `wrangler.toml` | Local config: D1 binding `DB`, Durable Objects `STORE` (`TxnStore`), `LIMITER` (`RateLimiter`) and `QUOTA` (`QuotaKeeper`), all with SQLite storage. No routes, no account id, `send_metrics = false`. |
| `src/index.ts` | Entry point; exports the handler and the two Durable Object classes. |
| `src/handler.ts` | Routing, auth, rate limit, body cap, validation, execution. |
| `src/validate.ts` | Strict schema validation of the request and every micro-operation. |
| `src/sql.ts`, `src/tables.ts` | Fixed parameterised statements and lazy DDL. |
| `src/d1.ts`, `src/store.ts` | The two backends. |
| `src/results.ts` | Rows to `out` values, exact BigInt sums. |
| `src/quota.ts`, `src/quota-do.ts` | Daily quotas per backend. |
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
- Daily quotas in the `QuotaKeeper` Durable Object (one instance,
  `anomaly-quota`, SQL storage): per backend and UTC day, 10,000 rows
  written and 10,000 admitted transactions. Each transaction is charged
  before it runs, one row per write micro-operation plus one on `_ix`
  tables, plus the DDL of an init request. Over a cap, or when the quota
  cannot be read, the answer is 429 `quota-exhausted` and nothing runs.
- Order of checks: route (404), auth (401), rate limit (429), content type
  (400), declared `Content-Length` (413), body bytes actually read, capped
  at 65536 (413), JSON and schema (400), level (`unsupported`), daily quota
  (429 `quota-exhausted`).
- Status codes: `bad-request` 400, `unauthorized` 401, `too-large` 413,
  `rate-limited` 429, `quota-exhausted` 429, `internal` 500 with
  `"status":"info"` (the outcome may be unknown). `unique-violation`,
  `unsupported`, `no-sentinel` and `result-too-large` are 200 with
  `"status":"fail"`. Failure bodies carry `"txn":[]`.
- Validation: unknown fields are rejected at every level; `id`, `tok` are
  safe integers `>= 0`; `attr`, `lo`, `hi` are safe integers; `grp` is in
  the `i16` range; `wbit` is in `0..=62` (ADR 0013); an `agg` predicate
  must carry `grp`; `tbl` indexes `tables`; `out`
  must be `null`; `lock` is optional boolean. At most 64 micro-operations,
  and at most as many tables as the allowlist holds (sentinel included,
  never more than 16). Table names must match `^anomaly_[a-z0-9_]{1,40}$`
  and appear in `TABLE_ALLOWLIST`; `anomaly_sentinel` is always allowed.
  Only `r`, `pr` and `agg` may touch `anomaly_sentinel`, except the init
  request's single insert.
- A `pr` returns at most 1000 rows; a larger result is refused, never
  truncated: `result-too-large` (`fail`) on `do`, where the transaction
  rolls back, and on `d1` for a transaction without writes; `internal`
  (`info`) on `d1` when the transaction wrote, since the batch committed.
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
`id INTEGER PRIMARY KEY, trace TEXT NOT NULL, attr INTEGER NOT NULL, w BIGINT NOT NULL, grp INTEGER NOT NULL`.
`w` is `2^wbit`, bound as decimal text and stored as a 64-bit integer;
`SUM` fetches the matching `w` values as text (`CAST(w AS TEXT)`, since a
JavaScript number is not exact above 2^53) and adds them as BigInt in the
Worker, `COUNT` is SQL. Traces are stored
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
6. Add the WAF rate-limit rule below.
7. `npx wrangler deploy`.
8. Rotate the secret after the run, or delete the Worker.

### WAF rate-limit rule

The Worker limits and charges authenticated requests only. A request with
a wrong or missing secret is answered 401 without touching a Durable
Object, but it still counts as a Worker request against the account's
daily allowance, and nothing in the Worker limits how many arrive. Before
deploying, add a Cloudflare WAF rate limiting rule on the Worker's route
(Security, WAF, Rate limiting rules):

- Match: the Worker's hostname, and either a path other than `/v1/txn`,
  a method other than `POST`, or no `Authorization` header.
- Characteristics: per IP address.
- Rate: 10 requests per 10 seconds; action Block for 10 minutes.

A second, looser rule on all traffic to the hostname bounds a client that
sends a wrong bearer secret. It must stay above the run's own rate: at the
default of 5 transactions per second the runner sends 300 requests per
minute, so a limit of 600 requests per minute per IP leaves room. Rate limiting rules are configured in the dashboard, not in
`wrangler.toml`. A `workers.dev` hostname cannot carry WAF rules; use a
route on a zone you control, or keep `workers_dev = false` and delete the
Worker after the run.

Each admitted transaction makes two or three Durable Object requests (the
limiter, the quota and, for `do`, the store). At the default 5
transactions per second a token holder can send far more limiter calls
per day than the Durable Object free allowance; the secret is the control
for that, so rotate it after each run.
