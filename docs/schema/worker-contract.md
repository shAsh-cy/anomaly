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
