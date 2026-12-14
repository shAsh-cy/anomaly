# Target: Cloudflare D1

Adapter: Worker HTTP (`targets/cloudflare/`, backend `d1`). Exercised in
this build only under `wrangler dev` (workerd), which proves the adapter and
Worker work and says nothing about hosted behaviour.

## Vendor claims (retrieved 2026-12-14)

- "By default, D1 provides the snapshot isolation that SQLite provides."
  (Building D1: a Global Database, https://blog.cloudflare.com/building-d1-a-global-database)
- "D1 runs the statements in order in one SQLite transaction and commits
  them together." (D1 Worker API, https://developers.cloudflare.com/d1/worker-api/d1-database/)
- "D1 read replication offers sequential consistency"; within a session
  reads are monotonic, writes are monotonic, writes follow reads, and reads
  see the session's own writes. "Sessions API is only available via the D1
  Worker Binding and not yet available via the REST API."
  (https://developers.cloudflare.com/d1/best-practices/read-replication/)

## Hypotheses

- H-D1-1: batches without read replication are serializable (SQLite runs
  one writer at a time); no G2-item, G2 or G-single.
- H-D1-2: with the Sessions API, each session observes a sequentially
  consistent history: no `-session` cycle classes within a session.
- H-D1-3: without sessions, reads from replicas may be stale (documented).

## Finding versus documented behaviour

Stale reads without the Sessions API are documented behaviour. A finding
would be: any cycle within one batch history under a single primary; a
session-order cycle when bookmarks are passed; a predicate read inconsistent
with an aggregate in the same batch.

## Budget

10,000 rows written per day including cleanup deletes; at most 5
transactions per second. Free allowance (D1 pricing page): 5 million rows
read and 100,000 rows written per day, 5 GB storage; 10 databases.
