# Field study: PostgreSQL isolation levels (claim C2)

Question: does Anomaly report anomalies that item-level checkers cannot
see, on a real database, without reporting anything the database's
documented guarantee rules out? The case is phantom write skew under
PostgreSQL REPEATABLE READ, which is snapshot isolation: two transactions
each read a predicate, each write a row the other's predicate would have
matched, and both commit. Every dependency in that cycle that runs
through a row the reader never saw is a predicate anti-dependency, so the
cycle is invisible to a checker that only sees the rows a read returned.

All numbers below come from `evidence/c2/results.json`. Hosted targets
are owner-run and have not been run.

## Method

Command (local PostgreSQL 19.0, cluster under `.local-data/pg/main`,
started by the command itself):

    anomaly experiment c2 --seeds 10 --duration 30s --max-txns 100 --processes 4 --out evidence/c2

For each family (A: rows with an `attr` predicate and aggregates; C:
predicate reads, inserts and deletes), each level (READ COMMITTED,
REPEATABLE READ, SERIALIZABLE), each variant (with and without an index on
`attr`) and each seed 0 to 9, the command runs 100 transactions from 4
client processes with no fault injection, then checks the history three
ways:

- Anomaly against the model the level claims (read-committed,
  snapshot-isolation for REPEATABLE READ, serializable) and against
  serializable.
- adya 0.1.0 on the item projection (`anomaly convert --to elle`; see
  `docs/ORACLES.md` for what the projection keeps), against the same two
  models.
- Elle: not run (elle-cli not installed).

A run is a headline run when Anomaly rules out serializable and adya,
given the same history's item projection, reports it serializable.
Wall time about 3 minutes on a shared host. Runs are not deterministic:
they depend on PostgreSQL's scheduling, so a rerun gives different counts.
The command deletes the previous run's kept histories before it starts.

## Results (local PostgreSQL 19.0)

Each cell is 10 runs. "Claimed" counts runs violating the model the
level claims; "not serializable" counts runs ruled out as serializable.

| Family | Level | Variant | Anomaly: claimed | Anomaly: not serializable | adya: claimed | adya: not serializable | Headline runs | Anomaly classes against serializable (runs) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| A | READ COMMITTED | indexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2-item (9), G2 (8), G-nonadjacent-predicate (7), G-single-predicate (7), G-nonadjacent (7) |
| A | READ COMMITTED | unindexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2 (10), G2-item (9), G-single-predicate (8), G-nonadjacent (5), G-nonadjacent-predicate (3) |
| A | REPEATABLE READ | indexed | 0 | 7 | 0 | 6 | 1 | G2 (6), G2-item (3) |
| A | REPEATABLE READ | unindexed | 0 | 8 | 0 | 8 | 0 | G2 (8), G2-item (4) |
| A | SERIALIZABLE | indexed | 0 | 0 | 0 | 0 | 0 | none |
| A | SERIALIZABLE | unindexed | 0 | 0 | 0 | 0 | 0 | none |
| C | READ COMMITTED | indexed | 0 | 10 | 0 | 10 | 0 | G-single-predicate (10), G2 (10), G2-item (10), G-single (9), G-nonadjacent (7), G-nonadjacent-predicate (4) |
| C | READ COMMITTED | unindexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2 (10), G2-item (9), G-nonadjacent (8), G-nonadjacent-predicate (5), G-single-predicate (5) |
| C | REPEATABLE READ | indexed | 0 | 8 | 0 | 7 | 1 | G2-item (6), G2 (5) |
| C | REPEATABLE READ | unindexed | 0 | 5 | 0 | 5 | 0 | G2-item (5), G2 (3) |
| C | SERIALIZABLE | indexed | 0 | 0 | 0 | 0 | 0 | none |
| C | SERIALIZABLE | unindexed | 0 | 0 | 0 | 0 | 0 | none |

Totals over the 120 runs:

- Neither checker reports a violation of the claimed model in any run.
- At SERIALIZABLE neither checker reports anything.
- At REPEATABLE READ only G2 and G2-item appear against serializable.
  There is no G-single, G-nonadjacent or lost update, which matches
  snapshot isolation.
- Anomaly rules out serializable in 28 of 40 REPEATABLE READ runs, adya
  in 26. There are 2 headline runs, both at REPEATABLE READ.
- No run has adya ruling out serializable while Anomaly does not.
- The index on `attr` makes no visible difference to the outcome at
  this sample size.

Headline histories, kept for replay (`anomaly check <file>`;
`tools/oracles/run-adya.sh <file> serializable` reports `valid` for each):

- `evidence/c2/histories/pg-rr-a-indexed-seed4.jsonl`
- `evidence/c2/histories/pg-rr-c-indexed-seed8.jsonl`

In both, Anomaly's G2 cycle has two transactions and two predicate
anti-dependency edges.

## Checking the headline by hand

`pg-rr-a-indexed-seed4.jsonl`, transactions T27 (process 1, ops 51 to
60) and T29 (process 2, ops 55 to 66), which overlap in time:

- T27 appends to row 5 of table 1, sums `attr` over the rows of table 0
  with `attr >= 1` and gets 1, counts the rows of table 1 with
  `attr >= 1`, then moves row 5 of table 1 to `attr = 4` (token 54).
- T29 sums the same predicate on table 0 and gets 1, reads the rows of
  table 1 with `attr >= 3` and gets only row 6, then inserts row 9 of
  table 0 with `attr = 1` (token 58).

T27's sum does not include row 9 at `attr = 1`, so T27 ran before T29's
insert. T29's read does not include row 5 of table 1 at `attr = 4`, so
T29 ran before T27's move. No serial order satisfies both. Under snapshot
isolation it is allowed: neither transaction writes a row the other
wrote, so first-committer-wins does not apply. This is the behaviour
PostgreSQL documents for REPEATABLE READ, so both sides agree with the
documentation: PostgreSQL did nothing wrong, and Anomaly reports a
serializability violation that the level permits.

adya's input for this history has no aggregate (the item projection
drops it) and represents T29's predicate read as an item read of row 6.
Neither of the facts that close the cycle, a row missing from a sum and a
row missing from a predicate read, survives the projection, so adya
correctly reports the projected history serializable. Elle reads the same
projection, so it cannot see this cycle either; it was not run.

## Other local engines (matrix only)

`anomaly experiment local --targets sqlite,turso,turso-mvcc --workloads
b,c,d,e-d --seeds 3 --duration 20s --max-txns 300 --out evidence/local`
ran SQLite (serializable), the Turso engine (serializable) and the Turso
engine with MVCC (snapshot isolation) in-process. No run violated the
claimed model in either checker. Turso MVCC was not serializable in 2 of
12 runs (family C, seed 0, G2-item from both checkers; family D, seed 0,
G2 from Anomaly and G2-item from adya), which snapshot isolation allows.
Families A and
E are not run on these engines: they need row locks (`FOR UPDATE`), which
SQLite does not support.

## Hosted targets

| Target | Status |
| --- | --- |
| Hosted PostgreSQL | owner-run, pending |
| Hosted libSQL | owner-run, pending |
| Hosted SQLite behind a Worker | owner-run, pending |
| Durable Object storage | owner-run, pending |

Hosted runs need accounts and network access that the evidence session
did not have.
