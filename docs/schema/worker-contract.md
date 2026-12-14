# Worker HTTP contract

Shared by `crates/anomaly-adapters` (client) and `targets/cloudflare`
(server). Fixtures: `docs/schema/worker-contract.fixture.json`. Owned by
the lead.

- `POST /v1/txn` only. Any other method or path: 404 with an empty body.
- `Authorization: Bearer <secret>`, compared in constant time; 401 otherwise.
- `Content-Type: application/json`, body at most 65536 bytes; 413 otherwise.
- No CORS headers. Errors carry a short code only, never internal detail.

Request:

```json
{"backend":"d1"|"do","tables":["t0"],"txn":[Mop...],"bookmark":null|"...","level":"serializable"}
```

`txn` uses the history `Mop` wire format with `out` null. Table indices
refer to `tables`; each name must match `^anomaly_[a-z0-9_]{1,40}$` and
be in the Worker's allowlist. The client never sends SQL.

Response (200):

```json
{"status":"ok"|"fail"|"info","txn":[Mop...],"error":null|"code","bookmark":null|"..."}
```

`txn` echoes the micro-operations with `out` filled for `ok`. Error codes:
`bad-request`, `unsupported`, `unique-violation`, `rate-limited` (429),
`unauthorized` (401), `too-large` (413), `internal`.

D1 runs the transaction as one batch; reads inside a batch cannot feed
later writes, which the workload does not need. The Durable Object backend
runs it inside `transactionSync`. `bookmark` is the D1 Sessions API
bookmark; the client passes back the last one it received in a session.

## Sentinel (amended 2026-12-14)

The sentinel table makes `anomaly init` a precondition for every run (R6).

- An *init request* is one whose `txn` is exactly one `ins` into the table
  `anomaly_sentinel` with `id` 0. It creates `anomaly_sentinel` (if absent),
  then the other tables named in `tables`, then inserts row 0. Repeating it
  returns `fail` with `unique-violation`, which the client treats as
  already initialised.
- Every other request first checks that `anomaly_sentinel` exists. If it
  does not, the Worker returns 200 with
  `{"status":"fail","txn":[],"error":"no-sentinel","bookmark":null}` and
  runs nothing. Workload tables are still created lazily once the sentinel
  exists.
- The client's sentinel check is a read of `anomaly_sentinel` id 0: `ok`
  with a non-empty trace means initialised; `no-sentinel`, or `ok` with an
  empty trace, means not initialised.

## Limits and quotas (amended 2026-12-14)

These bound what one bearer secret can spend of the free allowances
(`docs/targets`, CONTRIBUTING R6). They replace the earlier limits of 64
tables and 256 micro-operations.

- `txn` holds at most 64 micro-operations, the history default
  (`Limits::max_mops`). More is `bad-request` (400).
- `tables` holds at most as many names as the Worker's allowlist,
  `anomaly_sentinel` included, and never more than 16. More is
  `bad-request` (400).
- `anomaly_sentinel` is read-only for callers. A request may use `r`, `pr`
  and `agg` on it; any other micro-operation on it is `bad-request` (400),
  except the init request's single `ins` of id 0.
- Daily quotas, per backend (`d1` and `do` separately), per UTC day, kept
  in Durable Object storage in one instance for the whole Worker (not per
  token, not in memory): 10,000 rows written and 10,000 admitted
  transactions. A transaction is charged before it runs: one row per write
  micro-operation (`ap`, `mv`, `ins`, `del`, `ups`), one more when the
  table name ends in `_ix` (D1 bills index updates), and for an init
  request one per DDL statement. A transaction that would pass either cap
  is not run and gets 429 with
  `{"status":"fail","txn":[],"error":"quota-exhausted","bookmark":null}`.
  The same answer is given when the quota cannot be checked (fail closed).
  Requests rejected earlier (404, 401, 429 `rate-limited`, 400, 413) are
  not charged.
- `rate-limited` (429) remains the per-token per-second limit; it is
  transient. `quota-exhausted` (429) lasts until the next UTC day; the
  client treats it as `fail` and does not retry.
- A `pr` returns at most 1000 rows. The result is never truncated: a
  larger one makes the whole transaction refused. On `do` the transaction
  rolls back inside `transactionSync` and the answer is 200 with
  `{"status":"fail","txn":[],"error":"result-too-large","bookmark":null}`.
  On `d1` the batch has already committed when the rows are counted: a
  transaction without writes gets the same `result-too-large` `fail`; one
  with writes gets `internal` (500, `info`), because its writes took
  effect.

Error codes added: `quota-exhausted` (429, `fail`), `result-too-large`
(200, `fail`).
