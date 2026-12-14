# 0001 The runner is Rust

Status: accepted (planning decision)

## Decision

The workload runner is written in Rust, not Python.

## Reasons

- It shares the history types in `anomaly-history` with the checker, so the schema exists once.
- One toolchain and one coverage tool (`cargo llvm-cov`).
- Lower client overhead gives tighter real-time intervals, which makes real-time edges more precise.

## Consequences

No Python anywhere in the repository, and no PyO3 bindings.
