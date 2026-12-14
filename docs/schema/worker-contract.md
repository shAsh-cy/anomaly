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
