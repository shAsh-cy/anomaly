# 0009 Split G-nonadjacent by anti-dependency source

Status: accepted

## Context

The first model table let `repeatable-read` (Adya's PL-2.99, which forbids
every cycle whose anti-dependencies are all item anti-dependencies) allow a
`G-nonadjacent` cycle with only item anti-dependencies, because
`G-nonadjacent` mixed item and predicate cycles. That is a false negative
for repeatable-read, found by the checker workstream.

## Decision

Follow the `G-single` / `G-single-predicate` convention: `G-nonadjacent`
now means all anti-dependencies are item-tagged (matching Elle), and the
new class `G-nonadjacent-predicate` has at least one predicate-tagged
anti-dependency. `repeatable-read` forbids `G-nonadjacent`;
`snapshot-isolation` and stronger forbid both.

## Consequences

The checker searches eight cycle classes. Reports from before this change
used `G-nonadjacent` for both; none were published.
