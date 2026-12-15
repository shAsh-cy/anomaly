# 0017 A read past the transaction's own writes gets external edges

Status: accepted

## Context

ADR 0012 relaxed `internal`: a read after a transaction's own writes to
a row must show the own tokens in order, with other tokens allowed
between and after them, because read-uncommitted admits a foreign write
on top of an uncommitted own version. The relaxed rule kept such a read
internal: it gave no edges at all. So a history in which T inserts a
row, U appends to it, and T then reads U's version (`[1, 2]`) produced
no finding under any model, while the oracle rules it out under every
model: after an own applied write a read returns exactly the own latest
version (Adya's well-formedness rule; `sites.rs`, `Ctx::allowed`).
Review row 2 (`docs/theory/SOUNDNESS_REVIEW.md`).

## Decision

A read (item read, or a row of a predicate read) whose trace holds the
token of every own earlier write to the row, none of them a delete, and
ends in a token that is not the transaction's own, gets the edges of an
external read: `wr` from the writer of the last token, the `G1b` check,
and anti-dependencies to the versions after it. The `internal` rule is
unchanged, so read-uncommitted keeps the ADR 0012 behaviour.

Sound with respect to the oracle: every own earlier write is in the
trace, so each took effect, and the oracle then allows only the own
latest version; a trace ending past it is explained by no completion
under any model, so any finding these edges add is on a history the
oracle rules out everywhere. In the usual shape the foreign writer's
update read the own version (ADR 0010, `wr` from T to U), and the new
`wr` from U to T closes a `G1c` cycle: read-committed and stronger
models are ruled out, read-uncommitted is not. This is the strict
internal rule from read-committed up that ADR 0012 gave away, expressed
with an existing class, so no new anomaly class is needed.

## Consequences

`anomaly completeness` before and after (`docs/theory/COMPLETENESS.md`;
both runs over the same sets): over all synthetic pairs the misses fall
from 258,710 to 243,739 at read-committed, 294,835 to 279,893 at
repeatable-read, 297,290 to 282,683 at serializable and 300,612 to
289,847 at strict serializable; read-uncommitted is unchanged at
295,490. By cause, every recovered miss was `unrealisable` (1,701,933
to 1,606,331 pairs over all models): the oracle explains such a read by
no completion, so its witness is `no-completion`. The `strict-internal`
cause is unchanged at 11,103 pairs: those are reads with another token
between own tokens, or another `attr`, whose oracle witness is a cycle
class the new edges do not close. The reference-engine set is unchanged
(no engine level lets a read see past its own write).

Gates with this rule: `scripts/gate/enumerate.sh bounded` green
(including the syntactic sets and 100,000 `oracle_diff` cases), and a
660 s `oracle_diff` fuzzing run (488,293 executions, no crash). The
wide and random gates were run on the next commit, which adds only the
future-read check. Tests:
`foreign_version_past_own_writes_is_g1c_from_read_committed` in
`crates/anomaly-core/tests/fuzz_regressions.rs`. Read-uncommitted still
misses these histories (the oracle's well-formedness rule rules them
out; a dirty write followed by a read of it is, in practice, what an
engine without write locks returns), which is the remaining ADR 0012
loss.
