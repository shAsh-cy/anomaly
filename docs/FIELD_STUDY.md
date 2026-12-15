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

    anomaly experiment c2 --seeds 20 --profile random,skew --duration 30s --max-txns 100 --processes 4 --skew-processes 12 --out evidence/c2

Two workload profiles are run and published side by side, never merged:

- random: the default mixes of families A (rows with an `attr >= a`
  predicate, aggregates, item reads, appends, monotone moves, upserts
  and locking reads) and C (`BETWEEN` predicates, arbitrary moves), 4
  client processes.
- skew (ADR 0020): a profile designed to provoke predicate write skew,
  12 client processes. Each table has two hot groups, each split into a
  low and a high `attr` band. A transaction reads one band of a group
  (a predicate read and/or a `SUM` or `COUNT`, always with `grp = g`),
  then inserts a row into, or moves a row of the group into, the other
  band: two to four micro-operations. Two concurrent transactions of
  opposite directions each miss the other's write. In family A the
  reads are `attr >= 4` (high band) and `attr >= 0` (the whole group)
  and moves only go up, so the checker's exactness conditions hold;
  family C reads a band with `BETWEEN` and moves rows either way.
  Because the profile was built to produce this anomaly, its rates
  measure how often PostgreSQL lets designed write skew through, not
  how often an ordinary workload meets it.

For each profile, each family (A and C, or A-skew and C-skew), each
level (READ COMMITTED, REPEATABLE READ, SERIALIZABLE), each variant
(with and without an index on `attr`) and each seed 0 to 19, the command
runs up to 100 transactions with no fault injection, so each (profile,
level, variant) cell holds 40 runs, 20 per family. Serialization
failures are recorded as `fail`. Each history is checked three ways:

- Anomaly against the model the level claims (read-committed,
  snapshot-isolation for REPEATABLE READ, serializable) and against
  serializable.
- adya on the item projection (`anomaly convert --to elle`; see
  `docs/ORACLES.md` for what the projection keeps), against the same two
  models.
- Elle (elle-cli) on the same item projection and models when
  `ANOMALY_ELLE_JAR` is set; otherwise its column says "not run".

`evidence/c2/results.json` keeps the profiles apart (`cells` per
profile, level and variant; `table` per profile, family, level and
variant) and records, per run, the classes each checker reported and
whether it is a headline run: Anomaly rules out serializable, adya given
the item projection reports it serializable, and Elle does not rule it
out (the run records which external checkers that rests on). Headline
histories, and every history in which a checker rules out the claimed
model, are kept under `evidence/c2/histories/`, named
`pg-<level>-<workload>-<variant>-seed<n>.jsonl`. Runs are not
deterministic: they depend on PostgreSQL's scheduling, so a rerun gives
different counts. The command deletes the previous run's kept histories
before it starts.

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

## Draft: two skew-profile histories checked by hand

Draft, to be replaced by kept histories from `evidence/c2` when the
skew profile is in the published run. Both histories come from scratch
runs of

    anomaly run --target postgres --workload <a|c> --profile skew --level rr --processes 12 --max-txns 24 --seed 7

on local PostgreSQL. For each, Anomaly rules out serializable with a G2
cycle whose two edges are both predicate anti-dependencies, and
`tools/oracles/run-adya.sh <file> serializable` reports `valid`.

A-skew, transactions T0 (process 3, ops 0 to 16) and T8 (process 2, ops
8 to 41, so the two overlap):

- T0 reads the rows of table 1, group 0, with `attr >= 4` and gets none,
  then inserts row 14 into group 0 with `attr = 2` (token 6).
- T8 sums the weights of table 1, group 0, with `attr >= 0` (the whole
  group) and gets 0, reads the same predicate and gets no rows, then
  inserts row 12 with `attr = 5` (token 4) and row 13 with `attr = 4`
  (token 5).

T0's read would have returned row 12 (`attr = 5 >= 4`) had it run after
T8, so T0 precedes T8. T8's read and sum would have included row 14
(`attr = 2 >= 0`) had it run after T0, so T8 precedes T0. No serial
order satisfies both; rows are never deleted in this profile, so no
later write explains either miss. Snapshot isolation allows it: the two
transactions write different rows. Both reads returned nothing, so the
item projection has no read that either insert could precede, and adya
judges it serializable.

C-skew, transactions T0 (process 0, ops 0 to 6) and T3 (process 1, ops
3 to 8):

- T0 sums the weights of table 1, group 1, with `attr` between 0 and 3
  and gets 0 (no row), then inserts row 9 with `attr = 5` (token 1) and
  row 10 with `attr = 4` (token 2).
- T3 reads the rows of table 1, group 1, with `attr` between 4 and 7 and
  gets none, then inserts row 11 with `attr = 3` (token 3).

T0's sum misses row 11 (`attr = 3` is in [0, 3]), so T0 precedes T3;
T3's read misses row 9 (`attr = 5` is in [4, 7]), so T3 precedes T0.
The only later write to row 9 in the history, a move by process 2 (op
18), failed, and row 11 is never written again. This is the low and
high band write skew the profile is built to provoke, and REPEATABLE
READ permits it.

In the scratch C2 run below the skew profile also moves rows between
bands, and a move overwrites a row the other transaction read, which
the item projection keeps: in that run adya also reported `G2-item` in
every skew REPEATABLE READ run, so none of them was a headline run. The
two cycles above are the insert-only kind that adya cannot see.

Scratch C2 run (not evidence; 3 seeds, 10 s, 100 transactions):
`anomaly experiment c2 --profile random,skew --seeds 3 --duration 10s
--max-txns 100 --processes 4 --skew-processes 12`. Skew at REPEATABLE
READ: Anomaly ruled out serializable in 6 of 6 runs per variant, with
G2 in each; at SERIALIZABLE neither checker reported anything in 12
runs; no run violated the claimed model.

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
