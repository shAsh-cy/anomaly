# Consistency models

This file documents the consistency models as the brute-force oracle
(`crates/anomaly-oracle-brute/src/model.rs`) encodes them, with sources, and
lists where that encoding differs from the checker's table in
`crates/anomaly-core/src/models.rs`. The two tables use the same model names
and are written independently (rule R2).

## Sources

- Adya, "Weak Consistency: A Generalized Theory and Optimistic
  Implementations for Distributed Transactions", MIT PhD thesis, 1999. The
  direct serialization graph (DSG), item and predicate dependencies
  (including "changes the matches"), phenomena G0, G1a, G1b, G1c, G2-item,
  G2, and levels PL-1, PL-2, PL-2.99, PL-3.
- Adya, Liskov and O'Neil, "Generalized Isolation Level Definitions",
  ICDE 2000. The same phenomena and levels in short form.
- Kingsbury and Alvaro, "Elle: Inferring Isolation Anomalies from
  Experimental Observations", VLDB 2020. Version orders from list-append
  traces, the names G-single and G-nonadjacent, the `-process` and
  `-realtime` cycle variants, and the strong-session and strict model names.
- Cerone and Gotsman, "Analysing Snapshot Isolation". Snapshot isolation
  characterised as acyclicity of `(SO + WR + WW) ; RW?` over the dependency
  graph, where `SO` is session order. Venue and theorem number: owner to
  verify.

## The oracle's DSG

Nodes are the transactions that committed in a completion. Edges:

| Edge | Meaning |
| --- | --- |
| `ww` | Tj installs the next installed version of a row after Ti's |
| item `wr` | Tj reads a version Ti wrote |
| item `rw` | Ti reads version `x_k`; Tj installs the next installed version after `x_k` |
| predicate `wr` | Tj's version set holds `x_k`; Ti installed `x_i` at or before `x_k` that changes the matches |
| predicate `rw` | Ti's version set holds `x_k`; Tj installed `x_j` after `x_k` that changes the matches |
| process, session | Ti completed `ok` before Tj was invoked, same process or session |
| realtime | Ti's `ok` completion time is before Tj's invoke time |

Installed versions are the final applied write of a committed transaction
to a row. A version changes the matches of predicate P when it matches P
and its installed predecessor does not, or the reverse; `absent` and
tombstones never match. A predicate read also item-reads the rows it
returns. Every applied `ap`, `mv`, `del` and `ups` item-reads the version
it replaces, and one that found no row item-reads `absent` or the
tombstone (ADR 0010: updates are read-modify-write). A point read `r`
that returned no row (it read `absent` or a tombstone) is an empty
predicate read of its key (ADR 0011): its anti-dependency is
predicate-tagged; an update that found no row stays an item read. Reads of
a transaction's own versions add no edges.

## The table

| Model | Non-cycle conditions | Acyclic relation | Source |
| --- | --- | --- | --- |
| `read-uncommitted` | none | `ww` (no G0) | Adya PL-1 |
| `read-committed` | no G1a, G1b | `ww + wr` (no G0, G1c) | Adya PL-2 |
| `repeatable-read` | no G1a, G1b | `ww + wr + item rw` (no G1c, G2-item) | Adya PL-2.99 |
| `snapshot-isolation` | no G1a, G1b; repeated predicate reads agree | `D ; rw?` with `D = ww + wr` | Adya G1; Cerone and Gotsman |
| `serializable` | no G1a, G1b; repeated predicate reads agree | `ww + wr + rw` | Adya PL-3 |
| `strong-session-snapshot-isolation` | as SI | `D ; rw?` with `D = ww + wr + session` | Cerone and Gotsman (with `SO`); Elle naming |
| `strong-session-serializable` | as serializable | `ww + wr + rw + session` | Elle naming |
| `strict-serializable` | as serializable | `ww + wr + rw + process + session + realtime` | Elle naming |

`wr` and `rw` include both item and predicate edges unless marked. G1a and
G1b are enforced on every version a committed transaction reads (item
reads, the prior version of every applied update, an update or delete
that found no row, and every entry of a predicate read's version set):
above read-uncommitted the version must be installed, or the reader's own.
So `ww` orders installed versions only, as in Adya, while an update that
lands between two writes of another transaction is caught as G1b: it read
that transaction's intermediate version.

`D ; rw?` relates a to c when `a -D-> c`, or `a -D-> b -rw-> c`. It is
acyclic exactly when no cycle of the DSG has its anti-dependencies pairwise
non-adjacent, which covers both G-single (one anti-dependency) and
G-nonadjacent; write skew (two adjacent anti-dependencies) stays allowed.
Anti-dependencies of either tag count.

"Repeated predicate reads agree": two predicate reads (`pr` or `agg`) of the
same table and predicate in one transaction, with no write micro-operation
of that transaction to the table between them, chose the same version of
every row. This is the snapshot property restricted to predicate reads;
item reads are covered by the cycle condition.

Every model, read-uncommitted included, rejects completions that cannot
explain an observation (unknown token, incompatible traces, lifecycle
violations, a returned row or `attr` no version has, an aggregate no version
set produces) and completions in which a transaction does not see its own
earlier writes.

## Differences from `anomaly-core/src/models.rs`

The cycle and non-cycle sets match class for class: RU forbids G0; RC adds
G1c and G1a, G1a-predicate, G1b; RR adds G-single and G2-item; SI forbids
G0, G1c, G-single, G-single-predicate, G-nonadjacent and adds
internal-predicate; serializable adds G2-item and G2; the session models add
session order, strict adds process and realtime order (ADR 0011: session
guarantees relate transactions of one session only, and one process may
use several sessions). Points to check:

1. SI as a relation. The oracle checks acyclicity of `D ; rw?` instead of
   enumerating simple cycles and classifying them. A forbidden class found
   on a simple cycle is always a cycle of `D ; rw?`; the converse holds for
   closed walks. If the checker classifies only simple cycles it can only
   be less complete, not less sound.
2. RR and mixed cycles. A cycle with one item and one predicate
   anti-dependency is allowed by both tables under repeatable-read (core
   calls it G2). Adya's wording of G2-item ("a directed cycle having one or
   more item anti-dependency edges") could be read as forbidding it; the
   oracle follows the "item anti-dependencies only" reading. Owner to
   verify against the thesis.
3. Order edges leave only `ok` transactions. An `info` transaction's
   completion time says nothing about its commit time, so it gets no
   outgoing process, session or realtime edge, even in a completion where
   it committed. More generally an order edge needs the first transaction
   to complete before the second is invoked; `anomaly-core` adds session
   edges between overlapping transactions of one session, which the
   soundness gate flags.
4. Readers that did not commit. Results recorded by `fail` transactions and
   by `info` transactions that the completion treats as not committed
   constrain nothing (Adya constrains committed readers only). A checker
   that reports incompatible-order or internal anomalies from such reads is
   stricter than the oracle.
5. No-op updates. An `ap`, `mv` or `del` whose token is never observed may
   have matched no live row. The oracle treats it as a read of `absent` or
   of a tombstone, with the item edges that implies.
6. Upserts that update keep `attr` (ADR 0010, SPEC section 3 corrected);
   `attr`, `wbit` and `grp` apply only when the `ups` inserts the row. Both
   tables follow this reading.
7. Read-uncommitted and observed `info` writers: see H8 in `SOUNDNESS.md`.
   The oracle lets an observed `info` transaction be aborted under
   read-uncommitted, so its writes form no G0 cycle.
