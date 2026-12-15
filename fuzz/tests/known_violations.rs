//! Soundness violations found by `check_structured`, kept as regression
//! tests once fixed in the crate that owns them. Each test asserts the
//! correct verdict for both the checker and the oracle.
#![forbid(unsafe_code)]

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::io::{Limits, read_history};
use anomaly_oracle_brute::{Model, OracleLimits, OracleVerdict, decide_model};

/// The two minimised inputs of the P0 found on 2026-12-15.
const P0_LIFECYCLE: [&str; 2] = [
    include_str!("../regressions/p0-uncommitted-insert-lifecycle.jsonl"),
    include_str!("../regressions/p0-info-insert-lifecycle.jsonl"),
];

/// P0 found 2026-12-15 (`docs/FUZZING.md`), fixed in anomaly-core
/// (`versions.rs`, lifecycle of an uncommitted insert). First input: T1
/// never completes: it upserts row 3 (token 2), then inserts row 1
/// (token 4). T2 upserts row 1 and gets [8], reads row 3 as [2], and
/// commits. Legal at read-uncommitted: T1's upsert is applied, T2 inserts
/// row 1 and dirty-reads row 3, commits; T1's insert then fails on the
/// duplicate key and T1 aborts. The checker used to report
/// `lifecycle-violation` under every model. The second input is the same
/// shape with an `info` outcome. Both are consistent at read-uncommitted
/// and inconsistent above (G1a), for the oracle and the checker alike.
#[test]
fn uncommitted_insert_does_not_pin_the_trace() {
    for text in P0_LIFECYCLE {
        let h = read_history(text, &Limits::default()).expect("parse");
        let limits = OracleLimits::default();
        let report = check(&h, &CheckOptions::default());
        for m in Model::ALL {
            let oracle = decide_model(&h, m, &limits);
            let checker = report
                .models
                .iter()
                .find(|v| v.model == m.name())
                .map(|v| v.verdict);
            if m == Model::ReadUncommitted {
                assert_eq!(oracle, OracleVerdict::Consistent, "{}", m.name());
                assert_ne!(checker, Some(Verdict::Inconsistent), "{}: {:?}", m.name(), report.anomalies);
            } else {
                assert_eq!(oracle, OracleVerdict::Inconsistent, "{}", m.name());
                assert_eq!(checker, Some(Verdict::Inconsistent), "{}", m.name());
            }
        }
    }
}
