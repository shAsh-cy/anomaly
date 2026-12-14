# 0008 Clippy allowances

Status: accepted

## Decision

`clippy::pedantic` is denied through `-D warnings` with these workspace allowances:

- `module_name_repetitions`: names such as `TargetError` in `anomaly_target` read better than the alternative.
- `must_use_candidate`: noise on small accessors.
- `missing_errors_doc`: error enums are documented at the type.
- `match_same_arms`: lookup tables (models, mutations) stay one row per entry.

`unwrap_used` and `expect_used` are warned (so denied in gates) outside tests, via `clippy.toml`.
