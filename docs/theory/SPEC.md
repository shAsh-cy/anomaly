# Anomaly theory specification

Status: normative hypotheses. Each rule below is a hypothesis to be proven
or refuted in `SOUNDNESS.md`. The brute-force oracle (section 7) is the
judge. If a rule fails, the rule changes (with an ADR in `docs/adr/`); the
oracle does not.

## 1. Data model

Each workload table has these columns:

- `id BIGINT PRIMARY KEY`: unique, never reused, assigned by the client generator.
- `trace TEXT NOT NULL`: comma-separated, append-only list of write tokens.
  Every write to a row appends exactly one globally unique token. The trace
  observed by a read identifies the exact version read.
- `attr BIGINT NOT NULL`: the predicate attribute. Writes may change it.
- `w BIGINT NOT NULL`: a weight, a distinct power of two per row within one
  `grp` of a table, fixed at insert, used to make aggregates recoverable.
  Histories record the exponent `wbit`, 0 to 62, so `w = 2^wbit` and a
  group holds at most 63 rows (ADR 0013; format version 2). Until ADR
  0013 the weights were distinct across a whole table and stored as
  `NUMERIC`.
- `grp SMALLINT NOT NULL`: partition label used to keep predicate ranges
  small. Fixed at insert.

Each table exists in two variants per run, one with a secondary index on
`attr` and one without, so that index-range and sequential-scan code paths
are both exercised. The history header lists all tables in `tables` and the
indexed ones in `indexed`.

## 2. Micro-operations

A transaction is a list of micro-operations. The wire format is the `Mop`
type in `crates/anomaly-history/src/op.rs`; `tbl` is an index into the
header's `tables`.

| Op | Wire | Result recorded |
| --- | --- | --- |
| `r(tbl, id)` | `{"f":"r","tbl","id","out"}` | the trace read; `[]` when no row was returned |
| `ap(tbl, id, tok)` | `{"f":"ap",...}` | none |
| `mv(tbl, id, tok, attr')` | `{"f":"mv",...}` | none |
| `ins(tbl, id, tok, attr, w)` | `{"f":"ins",...,"wbit","grp"}` | none |
| `del(tbl, id, tok)` | `{"f":"del",...}` | none; `tok` names the tombstone |
| `pr(tbl, P)` | `{"f":"pr","pred","out"}` | rows `(id, trace, attr)` |
| `agg(tbl, P, count or sum)` | `{"f":"agg","func","out"}` | decimal string |
| `ups(tbl, id, tok, attr)` | `{"f":"ups",...,"out"}` | trace after the write |
| `fu(tbl, P or id)` | `r` or `pr` with `"lock": true` | as `r` or `pr` |

P is `attr >= a`, `attr <= b` or `attr BETWEEN a AND b`, optionally conjoined
with `grp = g`; an aggregate (`agg`) must be conjoined with `grp = g`
(ADR 0013); on the wire `{"lo":a,"hi":b,"grp":g}` with absent bounds
omitted. Bounds are inclusive.

An empty trace `[]` from `r` means the row was not visible: its version was
`absent` or `tombstone`. A predicate read never returns either.

Operations use the Jepsen lifecycle: `invoke`, then one of `ok`, `fail`
(definitely did not commit) or `info` (indeterminate), from the same
process. Each operation carries `process`, `session`, a monotonic `time` in
nanoseconds, and optionally `endpoint` and `error`.

## 3. Version orders

- Per row, the version order is inferred from traces as in Elle's
  list-append: every observed trace must be a prefix of a single longest
  trace. Incompatible traces are reported as `incompatible-order`.
- Lifecycle: the version before the first token is `absent`. A delete token
  is the final version, `tombstone`. A token after a tombstone, or a trace
  that does not start with the insert token, is a `lifecycle-violation`.
- Writes whose tokens are never observed have no known position. Each rule
  states how it treats them and must stay sound when their position is
  unknown.
- The `attr` of a version is known when the writer of its last token is
  known and every write since the row's insert is known (`ins` sets it,
  `mv` sets it, `ap` keeps it, `ups` sets it only when it inserts the row
  and keeps it otherwise), or when a predicate read returned that version
  with its `attr` (ADR 0010).
- Every update (`ap`, `mv`, `del`, `ups`) is read-modify-write: it reads
  the version it replaces, the token before its own in any trace, or
  `absent` or `tombstone` when it found no row and changed nothing. That
  read is an item read for every rule (ADR 0010).
- Order edges (process, session, real-time) go from a transaction that
  completed with `ok` to one invoked after that completion; never between
  overlapping transactions.
- Under read-uncommitted a trace may end in tokens of a `fail` writer, or
  of an `info` writer that may have aborted. Version orders ignore
  trailing tokens of `fail` writers. Traces that become prefix-compatible
  once trailing tokens of `fail` or `info` writers are removed are `G1a`,
  not `incompatible-order`; the row's version order is then unknown
  (broken) and its rows widen every aggregate bound (section 4.1, H6).
- Version orders hold installed versions only: the final write of each
  writer to the row. Intermediate versions are read (`G1b`) but are not
  `ww` predecessors or successors (ADR 0010).

## 4. Inference rules (hypotheses H1 to H8)

Notation: for a predicate read R of P on table t and a row x of t, `sat(v)`
says whether version v of x satisfies P. `absent` and `tombstone` never
satisfy P.

- **H1 Returned rows.** If R returns x with trace T, R read the version
  ending in T's last token: add `wr` from that token's writer to R. Also
  check that the returned `attr` equals the `attr` written by that version
  and that `sat` holds; a violation is `predicate-mismatch`, a definite bug
  independent of isolation level.
- **H2 Relevance.** A row none of whose known versions satisfies P imposes
  no predicate dependency on R. Rows that never match need not be
  considered.
- **H3 Candidate set.** For a relevant row x that R did not return, R read
  some version in `C(x, R) = { v : not sat(v) }` within x's known version
  order. Let `lo` and `hi` be the earliest and latest candidates in that
  order.
- **H4 Bound edges.** Add the derived edge `writer(lo) =>wr R` and
  `R =>rw writer(succ(hi))` when hi has a known successor. Each derived
  edge stands for a path of one dependency plus zero or more `ww` edges, so
  a cycle through it has the same count of anti-dependencies as some cycle
  in every completion. To be proven, including when lo is `absent` (then no
  `wr` edge) and when unobserved writes exist.
- **H5 Exactness.** If the candidate set is contiguous in version order, H3
  and H4 recover exactly the predicate dependencies Adya defines. Family A
  uses only monotone non-decreasing `attr` with predicates `attr >= a` and
  inserts, so non-matching versions form a prefix. Family B pre-inserts all
  rows, uses `attr <= b` with monotone `attr` and deletes, so non-matching
  versions form a suffix. Bounded ranges are allowed only in family C, where
  H4 gives sound but possibly incomplete edges; the precision loss is
  measured.
- **H6 Aggregates.** With `w` distinct powers of two, `SUM(w)` identifies
  the exact set of matching rows; `COUNT` alone identifies a set only when
  it is 0 or equals the number of relevant rows. Membership gives H1-style
  bound edges for matched rows (writer of the first matching version `=>wr`
  R) and H4 edges for unmatched rows. A `SUM` that is not a sum of distinct
  weights of rows that could match is `aggregate-mismatch`. Within one
  transaction, an aggregate and a predicate read of the same P with no
  intervening own writes must agree, otherwise `internal-predicate`.
- **H7 Upserts and FOR UPDATE.** `ups` behaves as a read of the prior
  version (revealed by `trace_after` minus the appended token) followed by
  an append, and yields both `wr` and `ww` edges. A unique-violation error on
  `ins` is an observation that the row existed but the transaction failed,
  so it contributes no edges. `fu` has read semantics in the dependency
  graph; its locking behaviour is exercised by workloads, not modelled.
  Under PostgreSQL READ COMMITTED a locking read may return a version newer
  than the statement snapshot; the rules must stay sound for that case.
- **H8 Indeterminate and failed writers.** An `info` transaction is included
  only if some read observed one of its tokens; otherwise it is treated as
  possibly not committed and contributes no edges. A `fail` transaction
  whose token is observed yields `G1a` (item) or `G1a-predicate`. Reads of
  tokens that are not a transaction's final write to that row yield `G1b`.


### 4.1 Amendments after the soundness review (2026-12-14)

`SOUNDNESS.md` refutes parts of H3, H4, H5, H6 and H8 with counterexample
histories checked by the oracle. These replacements are normative; the
original text above is kept as the record of the hypotheses.

- **H3 (replaced).** `C(x, R)` ranges over every version some completion
  may hold: `absent`, the observed prefix L, every version that unobserved
  writes of `ok` or `info` transactions may create after L, and the
  tombstone of any delete by an `ok` or `info` transaction (under
  read-uncommitted, `fail` transactions too).
- **H4 wr half (replaced).** H4 adds no `wr` edge for rows R did not
  return: `absent` is always a candidate, so `lo` is always `absent`.
- **H4 rw half (replaced).** Add `R =>rw writer(succ(hi))` only when the
  last version of L satisfies P, no `ok` or `info` transaction deletes x,
  and every unobserved `mv` or `ups` of x by an `ok` or `info` transaction
  sets an `attr` satisfying P; skip rows that R's own transaction writes.
- **H5 (narrowed).** Exactness is not claimed. Family A meets the H4 rw
  condition by construction; family B needs no delete of the row.
- **H6 (narrowed).** Relevance and "could match" range over the H3 set;
  the membership edge applies only when the first matching version is its
  writer's final write to the row.
- **H8 (narrowed).** Under read-uncommitted, an observed `info` writer may
  have aborted: G0 counts only cycles of `ok` transactions, and definite-bug
  classes must not rely on `info` or `fail` writers having committed.
- **Order edges.** See section 3: only from a completed `ok` transaction to
  one invoked after it completed.
- **H6 aggregates over unknown version orders.** A row whose version order
  is broken (it already carries its own finding) may have been counted
  with any version: it raises the COUNT bound and the SUM weights by its
  own, and it gives no membership or H4 edge. With such a row in the
  table only `COUNT = 0` identifies the matching set. An aggregate that
  only writes of `fail` or `info` transactions can explain is
  `G1a-predicate`, not `aggregate-mismatch`.

- **internal.** A read after the transaction's own effective writes to a
  row must show those tokens in order, starting with the own insert token
  when the transaction inserted the row. Other transactions' tokens may
  sit between or after them: read-uncommitted admits a write landing on
  an uncommitted version (ADR 0010), which `G1b` and the cycle classes
  forbid from read-committed up. An own `attr` is compared with a
  returned `attr`, or requires the row in a matching predicate result,
  only when no other transaction moves (`mv`) the row.

### 4.3 Per-group weights (ADR 0013)

- **H6 (per group).** Every aggregate carries `grp = g`. `SUM(w)` is a
  non-negative integer below 2^63; its bits name rows of group g by their
  `wbit`. A sum that is not such an integer, or has a bit set for no row
  of the group, or for a row that could not match (over the H3 set), is
  `aggregate-mismatch`, with the section 4.1 exceptions (broken version
  orders widen the bound; writes of `fail` or `info` transactions make it
  `G1a-predicate`). Rows of one group that share a `wbit` count as rows
  of unknown weight. Membership and H4 edges are unchanged, restricted to
  the group.

### 4.2 Empty point reads and session order (ADR 0011)

- An item read that returns no row is an empty predicate read of its key:
  its anti-dependency edges are predicate-tagged (`rw`, source
  `predicate`) and cycles through them take the predicate classes
  (`G-single-predicate`, `G-nonadjacent-predicate`, `G2`). Non-empty item
  reads are unchanged. The anti-dependency of a row returned by a
  predicate read stays item-tagged (H1); an edge's source always names
  its tag.
- Session order edges come from session order only. Process order edges
  are still built and their cycles reported with the `-process` suffix.
  Process and session order are incomparable: a cycle that needs both is
  classified with the `-realtime` suffix, since real-time order contains
  both.

## 5. Anomaly taxonomy and models

Edges carry a kind (`ww`, `wr`, `rw`, `realtime`, `process`, `session`) and
a source tag (`item`, `predicate`, or `order` for the last three kinds).

Cycle classes follow Elle's naming (`G0`, `G1c`, `G-single`,
`G-nonadjacent`, `G2-item`, each with `-process`, `-session` and
`-realtime` variants) and add predicate-inclusive classes:

- `G2`: a cycle with at least one anti-dependency, at least one of which is
  predicate-tagged, that is not a `G2-item`.
- `G-single-predicate`: a cycle with exactly one anti-dependency, which is
  predicate-tagged.
- `G-nonadjacent`: two or more anti-dependencies, none adjacent, all
  item-tagged (Elle's class).
- `G-nonadjacent-predicate`: the same with at least one predicate-tagged
  anti-dependency.

Non-cycle anomalies: `G1a`, `G1a-predicate`, `G1b`, `internal`,
`internal-predicate`, `predicate-mismatch`, `aggregate-mismatch`,
`incompatible-order`, `lifecycle-violation`, `duplicate-element`.

The model table lives in `crates/anomaly-core/src/models.rs` and is
documented with sources in `MODELS.md`. The strong-session models forbid
their cycle classes with no order edge or with session order (`-session`);
only strict serializable forbids `-process` and `-realtime` cycles (ADR
0011). Read-uncommitted forbids `G0` over `ok` transactions only.

## 6. Workload families

- A (growth): inserts, appends and monotone `mv`; predicates `attr >= a`;
  aggregates; item reads.
- B (shrink): rows pre-inserted in a setup phase; appends, monotone `mv`,
  deletes; predicates `attr <= b`.
- C (bounded): arbitrary `mv` values and `BETWEEN` predicates; sound but
  incomplete.
- D (item): Elle list-append only.
- E (sessions): A or D through sessions that hop between endpoints.

Generators are seeded, keep a small hot key space with rotation, and
produce transactions of 1 to 6 micro-operations.

## 7. Brute-force oracle

`anomaly-oracle-brute` decides, for a history H and model M, whether some
completion of H is consistent with M. A completion fixes: a total version
order per row extending the observed prefixes and placing unobserved writes
in every possible position; the exact version read by every predicate read
and aggregate consistent with its result; and whether each `info`
transaction committed. It builds the full Adya DSG with item and predicate
dependencies for that completion and checks M's forbidden cycles. H is
consistent with M if any completion passes.

Soundness gate: for every enumerated H and M, if `anomaly-core` reports H
inconsistent with M, the oracle must agree. Completeness is reported per
family, not gated.

The oracle shares no logic with `anomaly-core` beyond the history types.
