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
Wall time 4 min 18 s on a shared host. Runs are not deterministic: they
depend on PostgreSQL's scheduling, so a rerun gives different counts.

## Results (local PostgreSQL 19.0)

Each cell is 10 runs. "Claimed" counts runs violating the model the
level claims; "not serializable" counts runs ruled out as serializable.

| Family | Level | Variant | Anomaly: claimed | Anomaly: not serializable | adya: claimed | adya: not serializable | Headline runs | Anomaly classes against serializable (runs) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| A | READ COMMITTED | indexed | 0 | 10 | 0 | 10 | 0 | G2 (10), G2-item (9), G-single (9), G-single-predicate (7), G-nonadjacent (6), G-nonadjacent-predicate (6), internal-predicate (2) |
| A | READ COMMITTED | unindexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2-item (9), G2 (8), G-single-predicate (7), G-nonadjacent (3), G-nonadjacent-predicate (3) |
| A | REPEATABLE READ | indexed | 0 | 9 | 0 | 9 | 0 | G2 (9), G2-item (6) |
| A | REPEATABLE READ | unindexed | 0 | 7 | 0 | 6 | 1 | G2 (7), G2-item (6) |
| A | SERIALIZABLE | indexed | 0 | 0 | 0 | 0 | 0 | none |
| A | SERIALIZABLE | unindexed | 0 | 0 | 0 | 0 | 0 | none |
| C | READ COMMITTED | indexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2-item (10), G2 (9), G-single-predicate (8), G-nonadjacent (4), G-nonadjacent-predicate (3) |
| C | READ COMMITTED | unindexed | 0 | 10 | 0 | 9 | 1 | G-single (9), G2 (9), G-single-predicate (8), G2-item (7), G-nonadjacent (5), G-nonadjacent-predicate (4), internal-predicate (1) |
| C | REPEATABLE READ | indexed | 0 | 8 | 0 | 5 | 3 | G2 (6), G2-item (5) |
| C | REPEATABLE READ | unindexed | 0 | 7 | 0 | 6 | 1 | G2 (7), G2-item (5) |
| C | SERIALIZABLE | indexed | 0 | 0 | 0 | 0 | 0 | none |
| C | SERIALIZABLE | unindexed | 0 | 0 | 0 | 0 | 0 | none |

Totals over the 120 runs:

- Neither checker reports a violation of the claimed model in any run.
- At SERIALIZABLE neither checker reports anything.
- At REPEATABLE READ only G2 and G2-item appear against serializable.
  There is no G-single, G-nonadjacent or lost update, which matches
  snapshot isolation.
- Anomaly rules out serializable in 31 of 40 REPEATABLE READ runs, adya
  in 26. There are 5 headline runs at REPEATABLE READ and 1 at READ
  COMMITTED.
- No run has adya ruling out serializable while Anomaly does not.
- The index on `attr` makes no visible difference to the outcome at
  this sample size.

Headline histories, kept for replay (`anomaly check <file>`;
`tools/oracles/run-adya.sh <file> serializable` reports `valid` for each):

- `evidence/c2/histories/pg-rr-a-unindexed-seed9.jsonl`
- `evidence/c2/histories/pg-rr-c-indexed-seed4.jsonl`
- `evidence/c2/histories/pg-rr-c-indexed-seed5.jsonl`
- `evidence/c2/histories/pg-rr-c-indexed-seed8.jsonl`
- `evidence/c2/histories/pg-rr-c-unindexed-seed5.jsonl`
- `evidence/c2/histories/pg-rc-c-unindexed-seed5.jsonl` (READ COMMITTED)

In every headline history Anomaly's G2 cycle has two transactions and
two anti-dependency edges, of which at least one is a predicate edge (two
predicate edges in `pg-rr-a-unindexed-seed9` and `pg-rr-c-indexed-seed8`,
one item and one predicate in the other three REPEATABLE READ files).

## Checking the headline by hand

`pg-rr-a-unindexed-seed9.jsonl`, transactions T39 (process 0, ops 75 to
80) and T41 (process 3, ops 79 to 82), which overlap in time:

- T39 sums `attr` over rows of table 0 with `attr >= 1` and gets 5, then
  inserts row 11 with `attr = 2`.
- T41 moves row 10 to `attr = 2` (token 87), then reads, with `FOR
  UPDATE`, the rows of table 0 with `attr >= 1`. The read returns rows 1,
  3 and 10, not row 11.

T39's sum does not include row 10 at `attr = 2`, so T39 ran before T41's
move. T41's read does not include row 11, so T41 ran before T39's insert.
No serial order satisfies both. Under snapshot isolation it is allowed:
neither transaction writes a row the other wrote, so first-committer-wins
does not apply, and `FOR UPDATE` locks only rows that exist in the
snapshot. This is the behaviour PostgreSQL documents for REPEATABLE READ,
so both sides agree with the documentation: PostgreSQL did nothing wrong,
and Anomaly reports a serializability violation that the level permits.

adya's input for this history has no aggregate (the item projection
drops it) and represents T41's predicate read as item reads of rows 1, 3
and 10. Neither of the facts that close the cycle, a row missing from a
sum and a row missing from a predicate read, survives the projection, so
adya correctly reports the projected history serializable. Elle reads
the same projection, so it cannot see this cycle either; it was not run.

## Other local engines (matrix only)

`anomaly experiment local --targets sqlite,turso,turso-mvcc --workloads
b,c,d,e-d --seeds 3 --duration 20s --max-txns 300 --out evidence/local`
ran SQLite (serializable), the Turso engine (serializable) and the Turso
engine with MVCC (snapshot isolation) in-process. No run violated the
claimed model in either checker. Turso MVCC was not serializable in 3 of
12 runs (family B, seeds 0 and 1, G2-item from both checkers; family D,
seed 0, G2 from Anomaly and G2-item from adya), which snapshot isolation
allows. Families A and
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
