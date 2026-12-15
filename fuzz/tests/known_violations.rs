//! Soundness violations found by `check_structured` and not yet fixed in
//! the crate that owns them. Each test asserts the correct verdict, so it
//! fails until the fix lands; it is ignored so the fuzz crate's own tests
//! stay green. Remove the `ignore` when the owner fixes the bug.
#![forbid(unsafe_code)]

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::io::{Limits, read_history};
use anomaly_oracle_brute::{Model, OracleLimits, OracleVerdict, decide_model};

/// The two minimised inputs of the open P0.
const P0_LIFECYCLE: [&str; 2] = [
    include_str!("../regressions/p0-uncommitted-insert-lifecycle.jsonl"),
    include_str!("../regressions/p0-info-insert-lifecycle.jsonl"),
];

/// P0, found 2026-12-15 (`docs/FUZZING.md`). First input: T1 never completes: it
/// upserts row 3 (token 2), then inserts row 1 (token 4). T2 upserts
/// row 1 and gets [8], reads row 3 as [2], and commits. Legal at
/// read-uncommitted: T1's upsert is applied, T2 inserts row 1 and
/// dirty-reads row 3, commits; T1's insert then fails on the duplicate
/// key and T1 aborts. The checker reports `lifecycle-violation` ("the
/// trace does not start with insert token 4") under every model,
/// read-uncommitted included; the oracle finds the schedule above. The
/// second input is the same shape with an `info` outcome: T0 inserts and
/// moves row 4, then inserts row 1; T1 upserts row 1 ([8]) and reads row
/// 4 as [1, 2].
#[test]
#[ignore = "open P0 in anomaly-core (lifecycle check of an uncommitted insert)"]
fn uncommitted_insert_does_not_pin_the_trace() {
    for text in P0_LIFECYCLE {
        let h = read_history(text, &Limits::default()).expect("parse");
        let limits = OracleLimits::default();
        assert_eq!(
            decide_model(&h, Model::ReadUncommitted, &limits),
            OracleVerdict::Consistent
        );
        let report = check(&h, &CheckOptions::default());
        let ru = report
            .models
            .iter()
            .find(|m| m.model == "read-uncommitted")
            .expect("read-uncommitted verdict");
        assert_ne!(ru.verdict, Verdict::Inconsistent, "{:?}", report.anomalies);
    }
}

/// The current state, so a change in either side is noticed: the oracle
/// accepts the history at read-uncommitted and rejects it above; the
/// checker rejects it everywhere.
#[test]
fn uncommitted_insert_open_p0_current_verdicts() {
    for text in P0_LIFECYCLE {
        current_verdicts(text);
    }
}

fn current_verdicts(text: &str) {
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
        println!("{}: oracle {oracle:?}, checker {checker:?}", m.name());
        let expect = if m == Model::ReadUncommitted {
            OracleVerdict::Consistent
        } else {
            OracleVerdict::Inconsistent
        };
        assert_eq!(oracle, expect, "{}", m.name());
        assert_eq!(checker, Some(Verdict::Inconsistent), "{}", m.name());
    }
}
