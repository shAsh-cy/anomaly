# 0006 History wire format details

Status: accepted

## Context

Section 3.2 of the build specification names the micro-operations but leaves their encoding open.

## Decision

- Tokens are unsigned 64-bit integers, unique per history, and traces are JSON arrays of tokens (the database stores them comma-separated).
- An item read that returns no row records the empty trace `[]`. This covers both `absent` and `tombstone`, which a client cannot tell apart.
- `fu` is not a separate operation: `r` and `pr` carry `"lock": true`. One read path, one set of inference rules.
- Rows record the weight exponent `wbit` rather than `w`; aggregate results are decimal strings because `SUM(w)` over powers of two can exceed 64 bits.
- `grp` is fixed at insert and recorded on `ins` and `ups`.
- The header field `indexed` is the list of table names that carry the `attr` index.

## Consequences

The checker decodes `SUM` results into a bit set of row weights. Generators never reuse a `wbit` within a table.
