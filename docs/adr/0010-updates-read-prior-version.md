# 0010 Updates read the prior version; upserts keep attr on update

Status: accepted

## Context

The brute-force oracle and the checker disagreed on two points of the data
model that SPEC left implicit.

1. SPEC section 3 said an `ups` sets `attr`; the `Mop::Ups` contract said
   `attr` is used only when the row is inserted. Every adapter implements
   `INSERT ... ON CONFLICT (id) DO UPDATE SET trace = trace || ',' || tok`,
   which leaves `attr` unchanged.
2. A history where T1's append lands between two writes of T2 (T1 reads
   its own trace `[2, 1]`, T2 later writes token 3) was judged consistent
   with every model by the oracle, which orders installed versions only as
   in Adya, and G0 by the checker. No serial execution produces it: run
   either way, T1's append would follow token 3 or find no row.

## Decision

1. An updating `ups` appends its token and keeps `attr`; `attr`, `wbit` and
   `grp` apply only when the row is inserted. SPEC section 3 is corrected.
2. `ap`, `mv`, `del` and `ups` are read-modify-write: each implicitly reads
   the version it replaces (the token before its own in any trace that
   contains it, or `absent` or `tombstone` when it found no row). That read
   gets the usual item `wr`, `rw`, G1a and G1b treatment, in both the
   oracle and the checker. The example above is G1b: forbidden from
   read-committed up, allowed at read-uncommitted.

## Consequences

This adds edges and phenomena; it does not remove any. It matches how SQL
executes `UPDATE ... SET trace = trace || ...`, and it extends the existing
treatment of an update that finds no row as a read of `absent`. A write
over an uncommitted intermediate version is reported as G1b rather than as
a separate dirty-write class; a dedicated P0 dirty-write class is on the
roadmap.
