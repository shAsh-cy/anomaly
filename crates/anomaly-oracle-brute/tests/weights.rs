//! Per-group aggregate weights (ADR 0013, SPEC 4.3), checked by both the
//! checker and the oracle on the same hand-written histories.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::{AggFn, Family, Mop, OpType, Pred, Verdict};
use anomaly_oracle_brute::build::{HistoryBuilder, agg, ge};
use anomaly_oracle_brute::{Model, OracleLimits, OracleVerdict, decide_model};

fn ins_g(id: u64, tok: u64, attr: i64, wbit: u32, grp: i16) -> Mop {
    Mop::Ins {
        tbl: 0,
        id,
        tok,
        attr,
        wbit,
        grp,
    }
}

fn in_grp(g: i16) -> Pred {
    Pred {
        grp: Some(g),
        ..ge(1)
    }
}

/// Per model: (checker inconsistent, oracle verdict). Fails on any
/// soundness violation.
fn judge(h: &History) -> Vec<(bool, OracleVerdict)> {
    let rep = check(h, &CheckOptions::default());
    Model::ALL
        .iter()
        .map(|m| {
            let bad = rep
                .models
                .iter()
                .any(|v| v.model == m.name() && v.verdict == Verdict::Inconsistent);
            let o = decide_model(h, *m, &OracleLimits::default());
            assert!(
                !(bad && o == OracleVerdict::Consistent),
                "violation at {}: {:?}",
                m.name(),
                rep.anomalies.iter().map(|a| &a.name).collect::<Vec<_>>()
            );
            (bad, o)
        })
        .collect()
}

fn names(h: &History) -> Vec<String> {
    check(h, &CheckOptions::default())
        .anomalies
        .into_iter()
        .map(|a| a.name)
        .collect()
}

/// Rows 1 (group 0) and 2 (group 1) both weigh 2^1, then a sum over one
/// group returns `sum`.
fn two_groups(sum: &str) -> History {
    let mut b = HistoryBuilder::new(Family::A);
    b.txn(
        0,
        OpType::Ok,
        vec![ins_g(1, 1, 1, 1, 0), ins_g(2, 2, 1, 1, 1)],
    );
    b.txn(1, OpType::Ok, vec![agg(in_grp(0), AggFn::Sum, sum)]);
    b.build()
}

#[test]
fn equal_weights_in_different_groups_are_distinct() {
    let ok = two_groups("2");
    assert!(names(&ok).is_empty(), "{:?}", names(&ok));
    assert!(
        judge(&ok)
            .iter()
            .all(|&(bad, o)| !bad && o == OracleVerdict::Consistent)
    );
    for sum in ["4", "6", "8"] {
        let h = two_groups(sum);
        assert!(
            names(&h).contains(&"aggregate-mismatch".to_string()),
            "{sum}"
        );
        assert!(
            judge(&h)
                .iter()
                .all(|&(bad, o)| bad && o == OracleVerdict::Inconsistent),
            "{sum}"
        );
    }
}

#[test]
fn sums_that_are_not_small_integers_are_aggregate_mismatch() {
    for sum in [
        "9223372036854775808",
        "18446744073709551616",
        "x",
        "-2",
        "2.5",
    ] {
        let h = two_groups(sum);
        assert!(
            names(&h).contains(&"aggregate-mismatch".to_string()),
            "{sum}"
        );
        assert!(judge(&h).iter().all(|&(bad, _)| bad), "{sum}");
    }
    let mut b = HistoryBuilder::new(Family::A);
    b.txn(0, OpType::Ok, vec![ins_g(1, 1, 1, 1, 0)]);
    b.txn(1, OpType::Ok, vec![agg(in_grp(0), AggFn::Count, "one")]);
    let h = b.build();
    assert!(names(&h).contains(&"aggregate-mismatch".to_string()));
    assert!(judge(&h).iter().all(|&(bad, _)| bad));
}

/// Two rows of one group share a weight: their sum carries into a bit
/// that is no row's weight, and the oracle explains it (2^5 + 2^5 =
/// 2^6), while 2^7 stays unexplained. The group is not
/// clean, so the checker decodes nothing.
#[test]
fn shared_weights_in_a_group_decode_nothing() {
    for (sum, explained) in [("64", true), ("128", false)] {
        let mut b = HistoryBuilder::new(Family::A);
        b.txn(
            0,
            OpType::Ok,
            vec![ins_g(1, 1, 1, 5, 0), ins_g(2, 2, 1, 5, 0)],
        );
        b.txn(1, OpType::Ok, vec![agg(in_grp(0), AggFn::Sum, sum)]);
        let h = b.build();
        assert!(names(&h).is_empty(), "{sum}: {:?}", names(&h));
        let v = judge(&h);
        assert_eq!(v[0].1 == OracleVerdict::Consistent, explained, "{sum}");
    }
}

/// A row created in two ways (one create by a transaction that failed)
/// has an unknown weight: its group's sums decode nothing.
#[test]
fn a_row_created_with_two_weights_decodes_nothing() {
    let mut b = HistoryBuilder::new(Family::A);
    let failed = vec![ins_g(1, 2, 1, 4, 0)];
    b.invoke(1, 1, &failed);
    b.txn(0, OpType::Ok, vec![ins_g(1, 1, 1, 3, 0)]);
    b.txn(2, OpType::Ok, vec![agg(in_grp(0), AggFn::Sum, "16")]);
    b.complete(1, 1, OpType::Fail, failed);
    let h = b.build();
    assert!(!names(&h).contains(&"aggregate-mismatch".to_string()));
    judge(&h);
}

/// A bit only a failed transaction's insert explains is a dirty read
/// (`G1a-predicate`), allowed at read-uncommitted only.
#[test]
fn a_bit_of_a_failed_insert_is_g1a_predicate() {
    let mut b = HistoryBuilder::new(Family::A);
    let failed = vec![ins_g(3, 3, 1, 3, 0)];
    b.txn(0, OpType::Ok, vec![ins_g(1, 1, 1, 1, 0)]);
    b.invoke(1, 1, &failed);
    b.txn(2, OpType::Ok, vec![agg(in_grp(0), AggFn::Sum, "10")]);
    b.complete(1, 1, OpType::Fail, failed);
    let h = b.build();
    let n = names(&h);
    assert!(n.contains(&"G1a-predicate".to_string()), "{n:?}");
    assert!(!n.contains(&"aggregate-mismatch".to_string()), "{n:?}");
    let v = judge(&h);
    assert_eq!(v[0], (false, OracleVerdict::Consistent));
    assert!(v[1..].iter().all(|&(bad, _)| bad));
}
