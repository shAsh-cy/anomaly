# 0007 Gate stages start as placeholders

Status: accepted

## Context

Phase 0 requires the three gates to pass on an empty workspace with coverage and duplication active from the first commit.

## Decision

Each gate stage that depends on later work (integration tests, WASM build, enumeration, differential, fuzzing, planted table, benchmarks, Worker tests, end-to-end) is a script in `scripts/gate/` that prints that it is not built yet. Formatting, clippy, unit tests, TypeScript checks, coverage, duplication, `cargo deny`, `npm audit` and the generated-file check are live from the first commit.

## Consequences

`docs/STATUS.md` lists every placeholder stage under "Gate stages not yet live". A placeholder is replaced by the workstream that builds the stage; a gate never stays green by leaving a placeholder in place once the code exists.
