# Soundness of the inference rules

This file proves or refutes each hypothesis H1 to H8 of `SPEC.md` section 4
against the semantics of the brute-force oracle (`SPEC.md` section 7,
`crates/anomaly-oracle-brute`). Every counterexample and tricky case is a
unit test in `crates/anomaly-oracle-brute/src/tests_pred.rs`,
`tests_gate.rs` or `tests_basic.rs`, named after the rule (`h4_...`), so the oracle checks the
claims made here. Run them with
`cargo test -p anomaly-oracle-brute --lib`.

Summary:

| Rule | Verdict |
| --- | --- |
| H1 Returned rows | Sound under A1 to A6 |
| H2 Relevance | Sound (it only removes edges); its "no dependency" claim is false with unobserved writes |
| H3 Candidate set | Refuted as stated; replacement below |
| H4 Bound edges | `wr` half: vacuous as written, unsound if `absent` is dropped. `rw` half: refuted; sound replacement below |
| H5 Exactness | Refuted as stated (not exact); no soundness consequence beyond H4 |
| H6 Aggregates | `SUM` decoding sound; "could match" and the `COUNT` rule refuted; membership edge needs a condition |
| H7 Upserts and FOR UPDATE | Sound, including PostgreSQL READ COMMITTED locking reads |
| H8 Indeterminate and failed writers | Sound from read-committed up; refuted for read-uncommitted; G1b sound only on the version read |

The last sections judge three checker choices and give the soundness gate
results against `anomaly-core`.

## Assumptions

- A1 Unique tokens: every write micro-operation carries a token no other
  write micro-operation in the history carries.
- A2 Ids are never reused: no row is inserted again after a delete.
- A3 Every applied write appends exactly one token to the row's trace; an
  update or delete that matches no live row changes nothing.
- A4 The client records results faithfully: an `ok` transaction committed
  and every micro-operation in it succeeded with the recorded result; a
  `fail` transaction did not commit; `info` and a missing completion are
  unknown.
- A5 A read that returns a row returns its whole trace; tombstones and
  `absent` are never returned.
- A6 `ins` sets `attr`, `ups` sets it only when it inserts the row and
  keeps it when it updates (ADR 0010), `mv` sets it, `ap` and `del` keep
  it; `grp` and `wbit` are fixed by the inserting token.
- A7 (H6 only) Weights are distinct powers of two within a table.

## Oracle semantics in brief

A completion chooses which `info` transactions committed, a chain of
applied tokens per row, and the version every read chose. Observed traces
pin a prefix `L` of each chain; tokens nobody observed can only follow `L`
(the trace of the version ending at a token of `L` is exactly that prefix of
`L`, so nothing sits between two observed tokens). Installed versions are
the final applied write of each committed transaction to the row. Every
applied `ap`, `mv`, `del` and `ups` reads the version it replaces (ADR
0010), and one that found no row read `absent` or the tombstone; these
reads are item reads, with the usual `wr`, `rw`, G1a and G1b treatment. The
DSG and models are in `MODELS.md`. A history is consistent with a model if some
completion passes.

## What a derived edge must satisfy

The checker reports a cycle of derived edges. That report is sound for
model M if, in every completion C that M does not already reject for a
non-cycle reason, each derived edge `a => b` stands for a path from `a` to
`b` in the DSG of C such that the expanded closed walk is forbidden by M.
It suffices that:

- a derived `rw` edge expands to exactly one anti-dependency (same tag)
  followed by zero or more `ww` edges, or to a path with no
  anti-dependency at all;
- a derived `wr` or `ww` edge expands to a path with no anti-dependency.

Then the expansion has at most as many anti-dependencies as the derived
cycle, with the same tags, and two anti-dependencies that were separated by
a non-`rw` derived edge stay separated. So a derived G0 or G1c expands to a
walk with no anti-dependency (forbidden from read-committed up, G0 by all),
a derived G-single or G-nonadjacent to a walk that is a cycle of
`D ; rw?` (forbidden by SI and above), a derived G2-item to a walk whose
anti-dependencies are all item ones (forbidden by repeatable-read). Walks
decompose into simple cycles, one of which keeps the forbidden property for
every class above.

## H1 Returned rows

Claim: if R returns x with trace T, R read the version ending in T's last
token; add `wr` from that token's writer; the returned `attr` must equal the
version's `attr` and satisfy P.

Proof. By A1 and A5 the last token names one write and the version is the
chain prefix ending there, which is exactly T (A3). By A3 the trace lists
every write applied to x since its insert, in order, so the version's `attr`
is a function of T alone (A6): walk T and keep the `attr` of the last `ins`
or `mv`, or of the first token when it is an inserting `ups`. This holds even when the last token is an `ap` and even when
the writer is an `info` transaction (its micro-operations are in the
invoke). The `attr` of a version is therefore never "unknown" for a
returned row; any mismatch, or a returned row that does not satisfy P with
the row's `grp`, contradicts every completion. A predicate read item-reads
the rows it returns (Adya models a `SELECT` as a predicate read followed by
reads of the matched tuples), so the `wr` edge is an item `wr` edge in every
completion; its tag does not matter to any model, since only `rw` tags do.

Tests: `h1_attr_follows_the_whole_trace` (last token an `ap`; an updating
`ups` keeps `attr`), `predicate_mismatch_is_inconsistent_with_everything`.

## H2 Relevance

Claim: a row none of whose known versions satisfies P imposes no predicate
dependency.

Soundness: dropping edges never creates a reported cycle, so H2 cannot by
itself cause a false positive.

The claim itself is false when the row has unobserved writes by `ok` or
`info` transactions: an unobserved `mv` into P creates a matching version
after `L`, with real predicate edges in completions where it exists. This
matters for soundness only where another rule uses relevance positively; H6
does (below). Test: `h6_sum_of_a_row_moved_by_an_unobserved_write`.

## H3 Candidate set

Claim: for a relevant row x that R did not return, R read some version in
`C(x, R) = { v : not sat(v) }` within x's known version order.

Refuted. R can read a version outside the known order:

- a version after `L` created by an unobserved write of an `ok` or `info`
  transaction (test `h4_rw_edge_refuted_by_an_unobserved_move`);
- the tombstone of a delete by an `info` transaction (delete tokens are
  never observed, so H8 never includes such a transaction; test
  `h4_rw_edge_refuted_by_an_info_delete`).

Replacement (proposed SPEC text): "C(x, R) ranges over every version of x
that some completion may hold: `absent`, the versions of the observed prefix
L, every version that unobserved writes of `ok` or `info` transactions may
create after L, and the tombstone of any delete by an `ok` or `info`
transaction. Under read-uncommitted, writes of `fail` transactions count
too."

## H4 Bound edges

### The `wr` half

As written, `absent` is in C (it never satisfies P) and precedes every
version, so `lo` is always `absent` and the rule never adds a `wr` edge.
That is vacuously sound.

If an implementation drops `absent` from C (for example because a setup
transaction inserted the row), it is unsound for every model without real
time: R may serialise before the insert. Counterexample
(`h4_wr_edge_needs_absent_in_the_candidates`): I inserts row 1 with
`attr = 0`, Z inserts row 2, D deletes row 1 and appends to row 2, a reader
sees row 1 as `[1]`, and R runs `pr(attr <= 0)` returning only row 2 as
`[2]`. Without `absent`, lo is D's tombstone, so `D =>wr R`, and R's item
read of row 2 gives `R -rw-> D`: a G-single. The oracle finds the history
consistent with every model (R read `absent`: `R -rw-> I`, `Z -wr-> R`,
`R -rw-> D`, order Z, R, I, reader, D).

Proposed SPEC text: "H4 adds no `wr` edge." (Membership edges for returned
rows come from H1.)

### The `rw` half

Claim: add `R =>rw writer(succ(hi))` when hi has a known successor.

The worry about unobserved writes between hi and its successor does not
arise: if hi and succ(hi) are consecutive in an observed trace, nothing lies
between them in any completion. The rule fails for a different reason: R can
have read a version after succ(hi).

Counterexample 1 (`h4_rw_edge_refuted_by_an_info_delete`): S inserts rows 1
and 2 with `attr = 0` and completes; then, concurrently, D (`info`) deletes
row 1, and R runs `pr(attr <= 0)` returning only row 2 as `[2]`. The checker
sees no candidate for row 1 but `absent`, so hi is `absent`, succ(hi) is
S's insert, and `R =>rw S`; with `S -wr-> R` (row 2) that is a
G-single-predicate, so SI and serializable would be ruled out. The oracle
finds a completion for every model, strict-serializable included: D
committed and R read the tombstone (`D -wr-> R`). With a `fail` delete
instead, the oracle agrees the cycle is real (consistent only with RU, RC,
RR).

Counterexample 2 (`h4_rw_edge_refuted_by_an_unobserved_move`): S inserts rows
1 and 2 with `attr = 0`; concurrently T2 moves row 1 to `attr = 1` (token 3)
and appends 4 to row 2, T3 moves row 1 back to `attr = 0` (token 5, never
observed), a reader sees row 1 as `[1, 3]`, and R runs `pr(attr >= 1)`
returning nothing and reads row 2 as `[2, 4]`. Known order `[1, 3]`: hi is
`[1]`, succ(hi) is T2's, so `R =>rw T2`, and `T2 -wr-> R`: G-single. The
oracle finds a completion for every model: row 1 is `[1, 3, 5]` and R read
`[1, 3, 5]`. Without T3 the oracle agrees the cycle is real.

Sound replacement (proposed SPEC text): "Add `R =>rw writer(succ(hi))` only
when hi is the latest candidate in every completion: the last version of
the observed prefix L satisfies P, no `ok` or `info` transaction deletes x,
and every unobserved `mv` or `ups` of x by an `ok` or `info` transaction
sets an `attr` that satisfies P (with x's `grp`). Skip rows that R's own
transaction wrote before R."

Proof of the replacement. Fix a completion C that passes the non-cycle
rules of a model at least read-committed (under read-uncommitted `rw` edges
play no role). Under the condition every version after hi in C matches P:
versions in L after hi match by the choice of hi; versions after L are
created by `ap` (keeps a matching `attr`), `mv` or `ups` (set a matching
`attr`), and there is no tombstone. R did not return x, so the version v it
read does not match; v is installed or `absent` (no G1a, G1b; own versions
excluded), so v is at or before hi. Let T be writer(succ(hi)); T committed
(its token was observed by a committed reader, else G1a). T's installed
version t is at or after succ(hi), so it matches. Between v (no match) and
t (match) some installed version changes the matches; let w be the first
after v. Adya's predicate anti-dependency gives `R -rw-> writer(w)`, and the
installed versions from w to t give `writer(w) -ww-> ... -ww-> T`. That is
one predicate anti-dependency followed by `ww` edges. If R's own
transaction installed a version on that stretch, the path from it to T is
`ww` only, which has fewer anti-dependencies and still satisfies the
condition above. The case where succ(hi) is an intermediate version of T is
covered: the argument uses T's installed version, not succ(hi).

## H5 Exactness

Claim: with a contiguous candidate set H3 and H4 recover exactly Adya's
predicate dependencies; family A has a non-matching prefix, family B a
non-matching suffix.

Refuted as an exactness claim:

- Adya's definitions give a predicate edge for every version that changes
  the matches, not two bound edges; exactness holds only up to the paths
  described above.
- Family B: `absent` never matches and precedes the matching prefix, so the
  candidates are `absent` plus a suffix, which is not contiguous.
- With unobserved writes after L, completions hold edges H4 cannot know
  (completeness loss).

What does hold, by the H4 proof: in family A (inserts, `ap`, monotone
non-decreasing `mv`, `attr >= a`, no deletes) the replacement condition of
H4 holds automatically, because every version after a matching one matches.
So H4's `rw` half is sound for family A as written. In family B it needs the
no-delete condition; in family C it needs the full condition. Without
unobserved writes, family A's single change of the matches makes H4's `rw`
edge exactly Adya's edge.

## H6 Aggregates

- `SUM` decoding: under A7 a sum of distinct powers of two names one set of
  weights, so the matched set is exact. Sound.
- "A SUM that is not a sum of distinct weights of rows that could match is
  aggregate-mismatch": unsound if "could match" uses known versions only.
  Counterexample (`h6_sum_of_a_row_moved_by_an_unobserved_write`): rows 1
  and 2 at `attr = 0` with weights 2 and 4, an `ok` transaction moves row 2
  to `attr = 1` (never observed), then `SUM(w) WHERE attr >= 1` returns 4.
  Consistent with every model. Replacement: "could match" ranges over the
  H3 replacement set.
- `COUNT` equal to the number of relevant rows: unsound for the same reason.
  Counterexample (`h6_count_equal_to_known_relevant_rows_is_not_identifying`):
  row 1 is moved into P (observed), row 2 is moved into P by an unobserved
  write, and R's `COUNT` is 1 while R reads row 3 before the transaction
  that moved row 1 appended to it. The checker would take row 1 as matched,
  derive `T1 =>wr R`, and with `R -rw-> T1` (row 3) report G-single. The
  oracle finds every model consistent: R counted row 2. Without the
  unobserved move the oracle agrees (consistent only with RU and RC).
  Replacement: relevance over the H3 replacement set.
- Membership edge "writer of the first matching version `=>wr` R": sound
  when that version is the final write of its transaction to the row. Proof:
  let M be that installed version and v the matching version R read; every
  installed version before M fails to match, so the last change of the
  matches at or before v is at or after M, giving
  `writer(M) -ww-> ... -wr-> R`. Without the condition it fails when the
  writer's writes to the row are interleaved with another transaction's
  (`h6_membership_edge_needs_the_writers_final_token`: row 1 is
  `[1, 3, 6, 5]` with T writing 3 and 5 and U writing 6; T's installed
  version does not change the matches, so there is no path from T to R).
  Since ADR 0010 the interleaving itself is G1b (U's move reads T's
  intermediate version 3), so the counterexample stands only under
  read-uncommitted; the condition is still needed there.
- Internal-predicate between an aggregate and a predicate read of the same
  P with no intervening own write: sound for SI and stronger (both read the
  same version set), and only those models forbid it. Test
  `repeated_predicate_reads_must_agree_from_si_up`.

## H7 Upserts and FOR UPDATE

- `ups`: its recorded trace after the write ends with its own token (else
  no completion explains it) and its prefix is the prior version, exactly
  as for an item read (A1, A3). The `wr` edge from the prior version's
  writer is an item read edge; the `ww` edge follows from chain order.
  Sound. Tests: `upserts`. Since ADR 0010 the same holds for every applied
  `ap`, `mv` and `del`: the prior version is the token before its own in
  any trace that contains it.
- A unique-violation error on `ins` contributes no edges: sound (no edges).
- `fu` with read semantics: the version returned is the version read in
  every completion, so every item and predicate rule applies unchanged.
- PostgreSQL READ COMMITTED locking reads. The statement evaluates P on its
  snapshot, then returns the newest version of each matched row if it still
  matches; rows that only match in newer versions are not returned. The
  version set then mixes newer versions (returned rows) and snapshot
  versions (other rows). None of the proofs above assumes one snapshot per
  statement: H1 uses only the returned trace, the H4 replacement only uses
  "R did not return x, so it read a non-matching version". The read-committed
  model forbids only G0, G1 and G1c, which such reads do not create.
  Test `h7_postgres_read_committed_locking_read`: consistent with RU, RC and
  RR, inconsistent with SI and stronger (a G-single-predicate, correct for
  those models).

## H8 Indeterminate and failed writers

- "An `info` transaction is included only if some read observed one of its
  tokens": from read-committed up this is sound, because a completion where
  it did not commit has an aborted read (G1a). Under read-uncommitted it is
  unsound. Counterexample
  (`h8_observed_info_writer_need_not_commit_under_read_uncommitted`): T1
  (`ok`) and I (`info`) append to rows 1 and 2 in opposite orders and a
  reader sees `[1, 3, 4]` and `[2, 5, 6]`. Including I gives a G0 cycle;
  the oracle finds the history consistent with read-uncommitted (I aborted,
  dirty reads allowed). With I `ok` the G0 is real. Replacement: "Under
  read-uncommitted, G0 cycles count only when every transaction on them is
  `ok`."
- "Otherwise treated as possibly not committed and contributes no edges":
  sound for edges, but its writes still count as possible versions for H3,
  H4 and H6 (see the info-delete counterexample, where a delete token is
  never observed by construction).
- `info` transactions have no known commit time: no outgoing process,
  session or realtime edge.
- A `fail` transaction whose token is observed: G1a or G1a-predicate, sound
  from read-committed up (the oracle rejects every such completion).
- G1b: sound when applied to the version read (the last token of an
  observed trace, or the prior version of an applied update). Applied to every token of
  a trace it is unsound: reading `[1, 2]` where one transaction wrote both
  1 and 2 reads its final version (test `intermediate_read_is_g1b`, second
  half).

## Data-model facts the oracle relies on

These follow from SPEC sections 1 to 3 and are built into the oracle, not
chosen by it:

- Every applied write appends its token, so an observed trace lists every
  write before that version. An unobserved write never sits inside an
  observed trace; it follows the longest observed trace or has no effect.
- `ap`, `mv` and `del` on a missing row (`absent` or tombstone) change
  nothing and create no version, even if their transaction commits. The
  oracle treats such a write as a read of the missing row (the `UPDATE`
  evaluated its `WHERE id = x`), with the item edges of that read. An
  applied update reads the version it replaces (ADR 0010). `ins` on
  a live row fails its transaction, so an `ok` transaction's `ins` is the
  first token of its row.
- Aggregates and predicate reads range over the rows the history mentions;
  a row never inserted in the history is `absent` and matches nothing. So
  the history must contain every insert into the table, setup included.

## Checker choices judged with the oracle

- H8 under read-uncommitted (observed `info` writer treated as
  committed): unsound, see H8. The real checker reports G0 under
  read-uncommitted on the H8 counterexample.
- An empty item read taken as a read of `absent`, with `rw` to the writer
  of the row's first version, when no delete of the row exists anywhere in
  the history: sound. With no delete by any transaction, no completion has
  a tombstone, so `[]` is `absent` (under read-uncommitted `rw` edges play
  no role). The next installed version after `absent` is the first one; if
  the first token is an intermediate write of T, the edge expands to one
  item `rw` to the first installed version's writer and `ww` edges to T.
  Requires that "first version" is known: the first token of an observed
  trace, or the row's `ins` (always first). Test
  `checker_choice_empty_read_is_absent_without_any_delete`, whose second
  half shows why the condition must count `info` deletes.
- H1 plus an item `rw` from a returned row to the writer of the next
  version: sound. The returned row is an item read of an exact version;
  Adya's item anti-dependency goes to the next installed version, and when
  the next token is an intermediate write the edge expands to `rw` plus
  `ww` as above. Test `checker_choice_returned_row_gives_an_item_rw_edge`
  (forbidden by repeatable-read, since the anti-dependency is an item one).

## Soundness gate results against `anomaly-core`

Command:
`cargo test --release -p anomaly-oracle-brute --test soundness_gate -- --ignored --nocapture`
(oracle with ADR 0010; checker at `main` commit fe1d6da, before the
checker adopts ADR 0010).

Violations per model (checker inconsistent, oracle consistent):

| Set | Histories | RU | RC | RR | SI | SER | SS-SI | SS-SER | strict |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `tiny` | 17,685 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `deletes` | 2,362 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `wide` | 985,085 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `small` | 395,222 | 2,304 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| random, seeds 0 to 19,999 | 20,000 | 6 | 1 | 0 | 0 | 0 | 21 | 20 | 19 |
| random, seeds 0 to 999,999 | 1,000,000 | 314 | 25 | 0 | 0 | 0 | 935 | 885 | 847 |

No history was `TooLarge`. Each violation was classified by the checker's
anomaly names and falls in one of the groups below, each reduced to a unit
test in `tests_gate.rs` that pins the oracle's verdict (the real checker
flags each reduced history). Counts are for the 20,000 random histories
and `small`:

  1. Upsert `attr`: resolved by ADR 0010 (an updating `ups` keeps `attr`);
     no violations remain.
  2. Session order between overlapping transactions of one session
     (random: 21 SS-SI, 20 SS-SER, 19 strict; G-single-session,
     G-single-predicate-session, G1c-session). The checker adds a session
     edge from the earlier-invoked transaction even when it completes
     after the later one is invoked
     (`gate_finding_session_order_needs_completion_before_invoke`). Order
     edges need completion before invocation (SPEC section 3).
  3. Read-uncommitted treating writers that did not commit as committed or
     invisible (`small`: 2,064 duplicate-element and 96
     aggregate-mismatch with duplicate-element; random: 5
     aggregate-mismatch). An observed `info` transaction that inserts one
     row twice cannot have committed, and read-uncommitted allows reading
     its dirty insert (`gate_finding_observed_info_with_two_inserts_aborted`);
     an aggregate may count the dirty insert of a `fail` transaction
     (`gate_finding_read_uncommitted_counts_dirty_inserts`). The H8
     problem again.
  4. Internal after an unobserved update under read-uncommitted and
     read-committed (random: 1 RU, 1 RC;
     `gate_finding_internal_after_unobserved_update`): the update may have
     found no row, since under PL-2 each statement may read any committed
     version, `absent` included. From SI up the oracle agrees it is a
     definite bug.
  5. A write between two writes of another transaction (`small`: 144 G0
     under read-uncommitted only;
     `gate_finding_intermediate_versions_are_not_in_the_version_order`).
     T2 inserts a row and moves it, T1's move lands between the two and
     T1 reads its own version `[2, 1]`. Under ADR 0010 T1's move read T2's
     intermediate version, which is G1b: the oracle now finds the history
     inconsistent from read-committed up, and the checker's G0 verdict
     there is no longer a violation. Read-uncommitted allows G1b (PL-1),
     and `ww` orders installed versions only, so the checker's G0 is a
     violation under read-uncommitted until the checker adopts ADR 0010.

## What the bounded enumeration proves

`Enumerator` lists every history within its bounds (`ENUMERATION.md`). A
soundness run over it shows: for every listed history and every model, if
the checker says inconsistent, some completion search found none. It does
not show:

- anything about histories outside the bounds (more transactions, rows,
  micro-operations, other `attr` values or predicates, item reads with
  unknown results, histories with a `grp`);
- that the oracle's semantics are the right reading of Adya, Elle and
  Cerone and Gotsman: the oracle and the checker could share a mistaken
  reading of a definition. The pinned unit tests and this document are the
  check on that;
- anything for (history, model) pairs where the oracle answered
  `TooLarge` (counted separately);
- generator properties such as family A's monotone `attr`; the enumerator
  is family-agnostic, so it tests the rules without those guarantees.

Every counterexample above uses at most six transactions and three rows; the
`deletes` bounds include the info-delete counterexample's shape (setup, an
`info` delete, a predicate read).
