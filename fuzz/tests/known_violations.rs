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
                assert_ne!(
                    checker,
                    Some(Verdict::Inconsistent),
                    "{}: {:?}",
                    m.name(),
                    report.anomalies
                );
            } else {
                assert_eq!(oracle, OracleVerdict::Inconsistent, "{}", m.name());
                assert_eq!(checker, Some(Verdict::Inconsistent), "{}", m.name());
            }
        }
    }
}

/// P0 found 2026-12-16 by the `check_structured` smoke run, fixed in
/// anomaly-core (`internal.rs`). T0 upserts row 4 of table 1 (token 2);
/// T2 upserts it (token 6), then upserts token 7 and gets [6, 2, 7].
/// Under read-uncommitted T0's upsert may land between T2's two writes
/// (a dirty write: T0 read T2's intermediate version, G1b, which only
/// read-uncommitted allows), so the read [6, 2] after writing [6] is not
/// an `internal` anomaly. The checker used to report `internal` under
/// every model. Both are consistent at read-uncommitted and inconsistent
/// above (G1b and cycles through the dirty write).
#[test]
fn foreign_write_between_own_writes_is_not_internal() {
    let text = include_str!("../regressions/p0-upsert-chain-read-uncommitted.jsonl");
    let h = read_history(text, &Limits::default()).expect("parse");
    let limits = OracleLimits::default();
    let report = check(&h, &CheckOptions::default());
    assert!(
        !report.anomalies.iter().any(|a| a.name == "internal"),
        "{:?}",
        report.anomalies
    );
    for m in Model::ALL {
        let oracle = decide_model(&h, m, &limits);
        let checker = report
            .models
            .iter()
            .find(|v| v.model == m.name())
            .map(|v| v.verdict);
        if m == Model::ReadUncommitted {
            assert_eq!(oracle, OracleVerdict::Consistent, "{}", m.name());
            assert_eq!(checker, Some(Verdict::Consistent), "{}", m.name());
        } else {
            assert_eq!(oracle, OracleVerdict::Inconsistent, "{}", m.name());
            assert_eq!(checker, Some(Verdict::Inconsistent), "{}", m.name());
        }
    }
}

/// Per model: (oracle, checker) verdicts of `text`.
fn both(text: &str) -> (Vec<(OracleVerdict, Verdict)>, Vec<String>) {
    let h = read_history(text, &Limits::default()).expect("parse");
    let limits = OracleLimits::default();
    let report = check(&h, &CheckOptions::default());
    let v = Model::ALL
        .into_iter()
        .map(|m| {
            let checker = report
                .models
                .iter()
                .find(|v| v.model == m.name())
                .map_or(Verdict::Unknown, |v| v.verdict);
            (decide_model(&h, m, &limits), checker)
        })
        .collect();
    let names = report.anomalies.iter().map(|a| a.name.clone()).collect();
    (v, names)
}

/// Soundness review of 2026-12-15 (`docs/theory/SOUNDNESS_REVIEW.md`,
/// rows 11, 13 and 14), fixed by ADR 0015 (sums decode over clean groups
/// only). Row 11: a bit of a group-1 sum used to be pinned to the group-0
/// row of that weight. Row 13: two rows of one group sharing weight 2^0
/// give the sum 2, which used to be read as "no row has weight 2^1".
/// Row 14: three rows sharing weight 2^0 give the sum 3, whose popcount
/// used to be taken as the row count (`internal-predicate`). All three
/// are consistent with every model.
#[test]
fn sums_with_ambiguous_weights_are_not_mismatches() {
    for text in [
        include_str!("../regressions/review-sum-bit-of-another-group.jsonl"),
        include_str!("../regressions/review-sum-shared-weight-carry.jsonl"),
        include_str!("../regressions/review-sum-popcount-with-shared-weights.jsonl"),
    ] {
        let (v, names) = both(text);
        for (m, (oracle, checker)) in Model::ALL.iter().zip(v) {
            assert_eq!(oracle, OracleVerdict::Consistent, "{}", m.name());
            assert_eq!(checker, Verdict::Consistent, "{}: {names:?}", m.name());
        }
    }
}

/// Review row 12, weights as the workload generator assigns them: row 1
/// (group 0, weight 2^0) committed, row 2 (group 1, weight 2^0) inserted
/// only by a transaction that fails, and a group-1 SUM of 1. Legal at
/// read-uncommitted (a dirty read of the failed insert); `G1a-predicate`
/// above. The checker used to report `aggregate-mismatch` everywhere.
#[test]
fn sum_bit_of_a_failed_insert_in_its_own_group_is_g1a() {
    let (v, names) = both(include_str!(
        "../regressions/review-sum-dirty-insert-of-another-group.jsonl"
    ));
    assert!(
        !names.iter().any(|n| n == "aggregate-mismatch"),
        "{names:?}"
    );
    assert!(names.iter().any(|n| n == "G1a-predicate"), "{names:?}");
    for (m, (oracle, checker)) in Model::ALL.iter().zip(v) {
        let want = if *m == Model::ReadUncommitted {
            (OracleVerdict::Consistent, Verdict::Consistent)
        } else {
            (OracleVerdict::Inconsistent, Verdict::Inconsistent)
        };
        assert_eq!((oracle, checker), want, "{}", m.name());
    }
}

/// Review row 4, fixed by ADR 0016: a failed insert creates row 1 in
/// group 1, a `pr(grp = 1)` returns that version, and a later committed
/// insert creates row 1 in group 0. The group of the version read is that
/// of its own creator, so the row matches; the read is a dirty read,
/// legal at read-uncommitted and `G1a-predicate` above. The checker used
/// to add `predicate-mismatch` under every model. The oracle cannot
/// decide read-uncommitted here: it has one chain per row and no rolled
/// back versions (`SOUNDNESS.md`, shape c1b), so it reports inconsistent
/// everywhere and only the checker's verdicts are pinned.
#[test]
fn dirty_insert_is_matched_by_its_own_group() {
    let (v, names) = both(include_str!(
        "../regressions/review-dirty-insert-of-another-group.jsonl"
    ));
    assert!(
        !names.iter().any(|n| n == "predicate-mismatch"),
        "{names:?}"
    );
    assert!(names.iter().any(|n| n == "G1a-predicate"), "{names:?}");
    for (m, (_, checker)) in Model::ALL.iter().zip(v) {
        let want = if *m == Model::ReadUncommitted {
            Verdict::Consistent
        } else {
            Verdict::Inconsistent
        };
        assert_eq!(checker, want, "{}", m.name());
    }
}

/// A future read (Elle's term, reported by the comparison with Elle): T
/// reads row 1 as [1, 2] and only then appends token 2. No execution
/// under any model lets a read see a later write of its own transaction:
/// the oracle rules out every model, and the checker reports `internal`.
#[test]
fn future_read_is_internal_at_every_model() {
    let (v, names) = both(include_str!("../regressions/future-read.jsonl"));
    assert!(names.iter().any(|n| n == "internal"), "{names:?}");
    for (m, (oracle, checker)) in Model::ALL.iter().zip(v) {
        assert_eq!(oracle, OracleVerdict::Inconsistent, "{}", m.name());
        assert_eq!(checker, Verdict::Inconsistent, "{}", m.name());
    }
}
