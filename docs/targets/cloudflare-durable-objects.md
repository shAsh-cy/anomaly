# Target: Cloudflare Durable Objects (SQLite storage)

Adapter: Worker HTTP (backend `do`). A control target, expected to be
strictly serializable. Exercised in this build only under `wrangler dev`.

## Vendor claims (retrieved 2026-12-14)

From https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/:

- `transactionSync` "Invokes `callback()` wrapped in a transaction, and
  returns its result." "The callback must complete synchronously".
- "Each method is implicitly wrapped inside a transaction, such that its
  results are atomic and isolated".
- Storage is described as "transactional and strongly consistent". No
  explicit "serializable" statement was found.

## Hypotheses

- H-DO-1: every history through one object is strictly serializable: no
  cycle of any class, including `-realtime`.

## Finding versus documented behaviour

Any anomaly at all would be a finding, since a single object serialises all
requests.

## Budget

10,000 rows written and 10,000 requests per day; at most 5 transactions per
second. Free allowance (pricing page): 100,000 requests, 5 million rows read
and 100,000 rows written per day, 5 GB storage.
