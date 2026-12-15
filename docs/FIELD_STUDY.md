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
Wall time about 2 to 3 minutes on a shared host. Runs are not
deterministic: they depend on PostgreSQL's scheduling, so a rerun gives
different counts (two earlier runs of the same command gave 31 and 28 of
40 REPEATABLE READ runs ruled out by Anomaly, with 5 and 2 headline runs).
The command deletes the previous run's kept histories before it starts.

## Results (local PostgreSQL 19.0)

Each cell is 10 runs. "Claimed" counts runs violating the model the
level claims; "not serializable" counts runs ruled out as serializable.

| Family | Level | Variant | Anomaly: claimed | Anomaly: not serializable | adya: claimed | adya: not serializable | Headline runs | Anomaly classes against serializable (runs) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| A | READ COMMITTED | indexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2-item (10), G2 (9), G-single-predicate (8), G-nonadjacent (6), internal-predicate (2), G-nonadjacent-predicate (1) |
| A | READ COMMITTED | unindexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2 (10), G-single-predicate (9), G2-item (8), G-nonadjacent (4), G-nonadjacent-predicate (3) |
| A | REPEATABLE READ | indexed | 0 | 9 | 0 | 8 | 1 | G2 (7), G2-item (7) |
| A | REPEATABLE READ | unindexed | 0 | 9 | 0 | 8 | 1 | G2 (9), G2-item (6) |
| A | SERIALIZABLE | indexed | 0 | 0 | 0 | 0 | 0 | none |
| A | SERIALIZABLE | unindexed | 0 | 0 | 0 | 0 | 0 | none |
| C | READ COMMITTED | indexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2 (10), G2-item (10), G-nonadjacent (7), G-single-predicate (5), G-nonadjacent-predicate (3) |
| C | READ COMMITTED | unindexed | 0 | 10 | 0 | 10 | 0 | G-single (10), G2 (10), G-single-predicate (9), G2-item (9), G-nonadjacent (7), G-nonadjacent-predicate (3) |
| C | REPEATABLE READ | indexed | 0 | 8 | 0 | 6 | 2 | G2 (7), G2-item (4) |
| C | REPEATABLE READ | unindexed | 0 | 8 | 0 | 7 | 1 | G2 (7), G2-item (6) |
| C | SERIALIZABLE | indexed | 0 | 0 | 0 | 0 | 0 | none |
| C | SERIALIZABLE | unindexed | 0 | 0 | 0 | 0 | 0 | none |

Totals over the 120 runs:

- Neither checker reports a violation of the claimed model in any run.
- At SERIALIZABLE neither checker reports anything.
- At REPEATABLE READ only G2 and G2-item appear against serializable.
  There is no G-single, G-nonadjacent or lost update, which matches
  snapshot isolation.
- Anomaly rules out serializable in 34 of 40 REPEATABLE READ runs, adya
  in 29. There are 5 headline runs, all at REPEATABLE READ.
- No run has adya ruling out serializable while Anomaly does not.
- The index on `attr` makes no visible difference to the outcome at
  this sample size.

Headline histories, kept for replay (`anomaly check <file>`;
`tools/oracles/run-adya.sh <file> serializable` reports `valid` for each):

- `evidence/c2/histories/pg-rr-a-indexed-seed4.jsonl`
- `evidence/c2/histories/pg-rr-a-unindexed-seed9.jsonl`
- `evidence/c2/histories/pg-rr-c-indexed-seed5.jsonl`
- `evidence/c2/histories/pg-rr-c-indexed-seed9.jsonl`
- `evidence/c2/histories/pg-rr-c-unindexed-seed8.jsonl`

In every headline history Anomaly reports a G2 cycle with at least one
predicate anti-dependency: two predicate edges in `pg-rr-c-indexed-seed9`
and `pg-rr-c-unindexed-seed8`, one item and one predicate edge in
`pg-rr-c-indexed-seed5`, and, in the two family A files, a
three-transaction cycle with a `ww` edge.

## Checking the headline by hand

`pg-rr-c-unindexed-seed8.jsonl`, transactions T1 (process 0, ops 1 to
18) and T5 (process 3, ops 7 and 8, inside T1's span):

- T1 inserts row 4 of table 0 with `attr = 2` (token 1), reads the rows
  of table 1 with `attr` between 0 and 1 and gets none, upserts row 4
  again and inserts row 5 of table 1.
- T5 reads the rows of table 0 with `attr` between 2 and 2 and gets none,
  then upserts row 8 of table 1 with `attr = 0` (token 15); the upsert
  returns `[15]`, so it created the row.

T1's read does not include row 8 at `attr = 0`, so T1 ran before T5's
upsert. T5's read does not include row 4 at `attr = 2`, so T5 ran before
T1's insert. No serial order satisfies both. Under snapshot isolation it
is allowed: the two transactions write different rows, so
first-committer-wins does not apply. This is the behaviour PostgreSQL
documents for REPEATABLE READ, so both sides agree with the
documentation: PostgreSQL did nothing wrong, and Anomaly reports a
serializability violation that the level permits.

adya's input for this history represents each predicate read by the rows
it returned, here none. Neither fact that closes the cycle, a row missing
from a predicate read, survives the item projection, so adya correctly
reports the projected history serializable. Elle reads the same
projection, so it cannot see this cycle either; it was not run.

## Other local engines (matrix only)

`anomaly experiment local --targets sqlite,turso,turso-mvcc --workloads
b,c,d,e-d --seeds 3 --duration 20s --max-txns 300 --out evidence/local`
ran SQLite (serializable), the Turso engine (serializable) and the Turso
engine with MVCC (snapshot isolation) in-process. No run violated the
claimed model in either checker. Turso MVCC was not serializable in 4 of
12 runs, which snapshot isolation allows: family B seed 2 (G2-item from
both checkers), family C seeds 0 and 1 (predicate G2 from Anomaly; adya
judges the item projection serializable), and family D seed 0 (G2 from
Anomaly, G2-item from adya).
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
