# 0012 Internal reads admit other transactions' writes

Status: accepted

## Context

The `check_structured` fuzz target, run by the fuzz smoke stage of a
fresh-clone `make full` (2026-12-15), found a false positive at
read-uncommitted (`fuzz/regressions/p0-upsert-chain-read-uncommitted.jsonl`).
T2 upserts row 4 with token 6, then upserts it again with token 7 and gets
`[6, 2, 7]`; token 2 belongs to T0, which committed. The checker reported
`internal` ("T2 read row 4 as [6, 2] after writing [6]"), and `internal`
rules out every model, read-uncommitted included.

Under ADR 0010 a version order holds installed versions only, the final
write of each writer. The schedule T2 writes 6, T0 writes 2, T2 writes 7
has the installed order 2, 7 and no `G0`, so read-uncommitted, which
forbids only `G0` over `ok` transactions, allows it. The brute-force
oracle agrees: consistent at read-uncommitted, inconsistent at every
stronger model. `internal` assumed that no other write lands between a
transaction's own write and its later read of the row, which holds from
read-committed up but not at read-uncommitted.

## Decision

A read after the transaction's own effective writes to a row must show
those tokens in order, starting with the own insert token when the
transaction inserted the row; other transactions' tokens may sit between
or after them. An own `attr` is compared with a returned `attr`, or
requires the row in a matching predicate result, only when no other
transaction moves the row. A read that misses an own token is still
`internal`. SPEC section 4.1 states the rule
(`crates/anomaly-core/src/internal.rs`).

## Consequences

Soundness gate with one million random histories: 0 violations at every
model, oracle counts unchanged. Completeness falls where the old rule was
the only finding: on the small preset at strict serializable from 88.3%
to 87.5% (223,570 to 221,526 of 253,176 oracle-inconsistent histories;
at read-uncommitted 188,470 to 184,744 of 231,110), and on random
histories by 0.1 to 0.2 points per family.
tiny, deletes and wide are unchanged. The lost detections are real
violations from read-committed up that `G1b` and the cycle search do not
reach. Recovering them needs a variant of the strict rule that applies
from read-committed up only, which is a new anomaly class; it is listed
as open work, not done.
