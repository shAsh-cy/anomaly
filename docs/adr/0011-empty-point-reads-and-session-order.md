# 0011 Empty point reads are predicate reads; session order excludes process order

Status: accepted

## Context

An independent soundness review (2026-12-14) found two semantic choices
that the checker and the brute-force oracle share, so the soundness gate
cannot detect them.

1. A point read `r` that returns no row produced an item anti-dependency.
   In SQL, `SELECT ... WHERE id = $1` that matches no tuple is a predicate
   read with an empty result; in Adya's model its anti-dependency is a
   predicate anti-dependency. PL-2.99 (repeatable read) allows predicate
   anti-dependency cycles. An engine that holds long item locks and short
   range locks (lock-based repeatable read) can execute: T1 reads x and
   finds nothing, T2 inserts x and appends to y and commits, T1 reads y
   and sees the append. The checker and oracle reported G-single, which
   forbids repeatable read: a false positive for such engines.
2. The strong-session models enforced process order as well as session
   order. Session guarantees (Daudjee and Salem; Cerone and Gotsman)
   relate transactions of one session only, and the history schema lets
   one process use several sessions. A process that commits on session 1
   and then reads stale data on session 2 is legal under strong-session
   snapshot isolation.

## Decision

1. A point read that returns no row derives its anti-dependency edges
   with the predicate tag (rw-predicate), as an empty predicate read of
   the single key. Cycles through it are classified with the predicate
   classes (G-single-predicate, G2). Non-empty point reads are unchanged.
2. Session order edges come from session order only. Process order edges
   are still built and reported with the `-process` suffix, but no model
   below strict serializable forbids them; strict serializable forbids
   them through real-time order, which contains process order.

Both the checker and the oracle implement the same semantics.

## Consequences

- Completeness cost: histories whose only cycle runs through an empty
  point read are no longer reported under repeatable read (they are still
  reported under snapshot isolation and above, which forbid the predicate
  classes). Stale reads across sessions of one process are reported only
  under strict serializable.
- No current target is affected: PostgreSQL repeatable read is snapshot
  isolation, and the runner gives every new session a new process id.
