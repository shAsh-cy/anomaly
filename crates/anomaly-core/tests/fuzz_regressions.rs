//! Inputs found by fuzzing, pinned with their correct verdicts.
#![allow(clippy::unwrap_used)]

mod common;

use anomaly_history::io::{Limits, read_history};
use anomaly_history::{OpType, Verdict};
use common::*;

fn check_text(text: &str) -> anomaly_history::Report {
    run(&read_history(text, &Limits::default()).unwrap())
}

/// Only read-uncommitted admits these histories: the inserting
/// transaction must have aborted, so the other read is a dirty read.
fn consistent_only_at_ru(rep: &anomaly_history::Report) {
    assert!(
        !names(rep).iter().any(|n| n == "lifecycle-violation"),
        "{:?}",
        names(rep)
    );
    assert!(names(rep).iter().any(|n| n == "G1a"), "{:?}", names(rep));
    for m in &rep.models {
        let want = if m.model == "read-uncommitted" {
            Verdict::Consistent
        } else {
            Verdict::Inconsistent
        };
        assert_eq!(m.verdict, want, "{}: {:?}", m.model, names(rep));
    }
}

/// T1 (invoke only) upserts row 3 and inserts row 1; T2 upserts row 1,
/// getting [8], and reads row 3 as [2]. Under read-uncommitted: T1's
/// upsert applies, T2 inserts row 1 by its upsert, dirty-reads row 3 and
/// commits, then T1's insert of row 1 fails on the duplicate key and T1
/// aborts. The trace [8] not starting with T1's insert token is no
/// lifecycle violation.
#[test]
fn uncommitted_insert_that_failed_on_an_existing_row() {
    let text = r#"{"v":2,"workload":"c","tables":["t0","t1"],"indexed":[],"target":"fuzz","seed":0}
{"index":0,"process":1,"session":1,"type":"invoke","time":0,"txn":[{"f":"ups","tbl":0,"id":3,"tok":2,"attr":3,"wbit":3,"grp":1,"out":null},{"f":"ins","tbl":0,"id":1,"tok":4,"attr":3,"wbit":1,"grp":1}]}
{"index":1,"process":2,"session":0,"type":"invoke","time":20,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":null},{"f":"r","tbl":0,"id":3,"lock":true,"out":null}]}
{"index":2,"process":2,"session":0,"type":"ok","time":35,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":[8]},{"f":"r","tbl":0,"id":3,"lock":true,"out":[2]}]}
"#;
    consistent_only_at_ru(&check_text(text));
}

/// The same with an `info` outcome (fuzz/regressions/
/// p0-info-insert-lifecycle.jsonl): T0's insert of row 1 failed, so T0
/// aborted and the read of row 4 as [1, 2] is dirty.
#[test]
fn info_insert_that_failed_on_an_existing_row() {
    let text = r#"{"v":2,"workload":"d","tables":["t0","t1"],"indexed":["t0"],"target":"fuzz","seed":0}
{"index":0,"process":0,"session":0,"type":"invoke","time":0,"txn":[{"f":"ins","tbl":0,"id":4,"tok":1,"attr":2,"wbit":4,"grp":0},{"f":"mv","tbl":0,"id":4,"tok":2,"attr":0},{"f":"ins","tbl":0,"id":1,"tok":3,"attr":0,"wbit":1,"grp":1}]}
{"index":1,"process":0,"session":0,"type":"info","time":35,"txn":[{"f":"ins","tbl":0,"id":4,"tok":1,"attr":2,"wbit":4,"grp":0},{"f":"mv","tbl":0,"id":4,"tok":2,"attr":0},{"f":"ins","tbl":0,"id":1,"tok":3,"attr":0,"wbit":1,"grp":1}]}
{"index":2,"process":1,"session":0,"type":"invoke","time":70,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":0,"wbit":1,"grp":1,"out":null},{"f":"r","tbl":0,"id":1,"out":null}]}
{"index":3,"process":1,"session":0,"type":"ok","time":75,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":0,"wbit":1,"grp":1,"out":null},{"f":"r","tbl":0,"id":1,"out":[8]}]}
{"index":4,"process":1,"session":0,"type":"invoke","time":80,"txn":[{"f":"r","tbl":0,"id":4,"lock":true,"out":null}]}
{"index":5,"process":1,"session":0,"type":"ok","time":85,"txn":[{"f":"r","tbl":0,"id":4,"lock":true,"out":[1,2]}]}
"#;
    consistent_only_at_ru(&check_text(text));
}

/// A committed insert whose token does not start the trace stays a
/// lifecycle violation.
#[test]
fn committed_insert_not_first_is_a_lifecycle_violation() {
    let text = r#"{"v":2,"workload":"c","tables":["t0"],"indexed":[],"target":"fuzz","seed":0}
{"index":0,"process":1,"session":1,"type":"invoke","time":0,"txn":[{"f":"ins","tbl":0,"id":1,"tok":4,"attr":3,"wbit":1,"grp":1}]}
{"index":1,"process":1,"session":1,"type":"ok","time":5,"txn":[{"f":"ins","tbl":0,"id":1,"tok":4,"attr":3,"wbit":1,"grp":1}]}
{"index":2,"process":2,"session":0,"type":"invoke","time":20,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":null}]}
{"index":3,"process":2,"session":0,"type":"ok","time":35,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":[8]}]}
"#;
    let rep = check_text(text);
    assert!(
        names(&rep).iter().any(|n| n == "lifecycle-violation"),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}

/// Fuzz smoke input (`fuzz/regressions/p0-upsert-chain-read-uncommitted.jsonl`).
/// T0 upserts row 4 of table 1 (token 2); T2 upserts it (token 6), then
/// upserts token 7 and gets [6, 2, 7]. Under read-uncommitted T0's upsert
/// may land between T2's two writes (ADR 0010: T0 then read T2's
/// intermediate version, G1b), so [6, 2] after writing [6] is no
/// `internal` anomaly. The brute-force oracle agrees: consistent at
/// read-uncommitted only (checked in `fuzz/tests/known_violations.rs`).
#[test]
fn foreign_write_between_own_writes_is_not_internal() {
    let rep = check_text(include_str!(
        "../../../fuzz/regressions/p0-upsert-chain-read-uncommitted.jsonl"
    ));
    assert!(
        !names(&rep).iter().any(|n| n == "internal"),
        "{:?}",
        names(&rep)
    );
    assert!(names(&rep).iter().any(|n| n == "G1b"), "{:?}", names(&rep));
    for m in &rep.models {
        let want = if m.model == "read-uncommitted" {
            Verdict::Consistent
        } else {
            Verdict::Inconsistent
        };
        assert_eq!(m.verdict, want, "{}: {:?}", m.model, names(&rep));
    }
}

/// An own token missing from a later read stays `internal`.
#[test]
fn own_token_missing_from_a_later_read_is_internal() {
    let mut b = B::new(anomaly_history::Family::D);
    b.ok(0, &[ins(1, 1, 0)]);
    b.ok(1, &[ins(2, 5, 0), ap(2, 6), r(2, &[5, 7])]);
    b.ok(2, &[ap(2, 7)]);
    let rep = run(&b.history());
    assert!(
        names(&rep).iter().any(|n| n == "internal"),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}

/// A foreign `mv` may land after an own write under read-uncommitted, so
/// a returned `attr` that differs from the own one is no `internal`
/// anomaly then; after a foreign `ap`, which keeps `attr`, it still is.
#[test]
fn own_attr_check_allows_a_foreign_move() {
    for foreign_mv in [true, false] {
        let mut b = B::new(anomaly_history::Family::C);
        let foreign = if foreign_mv { mv(2, 3, 9) } else { ap(2, 3) };
        let own = [ins(2, 1, 5), pr(ge(0), &[(2, &[1, 3], 9)])];
        b.begin(1, &own);
        b.ok(2, &[foreign]);
        b.end(1, OpType::Ok, &own);
        let rep = run(&b.history());
        let internal = names(&rep).iter().any(|n| n == "internal");
        assert_eq!(internal, !foreign_mv, "{foreign_mv}: {:?}", names(&rep));
        if foreign_mv {
            assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
        }
    }
}

/// Soundness review row 4 (`fuzz/regressions/review-dirty-insert-of-another-group.jsonl`,
/// ADR 0016): a `pr(grp = 1)` returns the version of a failed insert in
/// group 1 while the committed insert of the same id is in group 0. The
/// version's own creator decides its group: a dirty read, no
/// `predicate-mismatch`.
#[test]
fn dirty_insert_is_matched_by_its_own_group() {
    let rep = check_text(include_str!(
        "../../../fuzz/regressions/review-dirty-insert-of-another-group.jsonl"
    ));
    let n = names(&rep);
    assert!(!n.iter().any(|x| x == "predicate-mismatch"), "{n:?}");
    assert!(n.iter().any(|x| x == "G1a-predicate"), "{n:?}");
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
}

/// ADR 0017 (soundness review row 2): T inserts row 1, U appends token 2,
/// and T then reads `[1, 2]`. Every own write took effect, so T had to
/// read its own latest version; reading U's version past it gives the
/// `wr` edge U to T, and U's append read T's insert (T to U): `G1c` from
/// read-committed up. Read-uncommitted, where `G1c` is allowed, stays
/// consistent (ADR 0012).
#[test]
fn foreign_version_past_own_writes_is_g1c_from_read_committed() {
    let mut b = B::new(anomaly_history::Family::D);
    let own = [ins(1, 1, 0), r(1, &[1, 2])];
    b.begin(1, &own);
    b.ok(2, &[ap(1, 2)]);
    b.end(1, OpType::Ok, &own);
    let rep = run(&b.history());
    assert!(
        has_cycle(
            &rep,
            anomaly_history::CycleBase::G1c,
            anomaly_history::OrderTag::None
        ),
        "{:?}",
        names(&rep)
    );
    assert!(
        !names(&rep).iter().any(|n| n == "internal"),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
}

/// The ADR 0017 rule needs every own token in the trace: after an own
/// append that is not in `[1, 2]` (it may have found no row), the read
/// sees the database as before.
#[test]
fn foreign_version_without_own_tokens_keeps_its_edges() {
    let mut b = B::new(anomaly_history::Family::D);
    b.ok(0, &[ins(1, 1, 0)]);
    let own = [ap(1, 3), r(1, &[1, 2])];
    b.begin(1, &own);
    b.ok(2, &[ap(1, 2)]);
    b.end(1, OpType::Ok, &own);
    let rep = run(&b.history());
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
}

/// A future read: T reads `[1, 2]` and appends token 2 afterwards. No
/// model lets a read see a later write of its own transaction, so it is
/// `internal`; the oracle agrees (`fuzz/tests/known_violations.rs`).
#[test]
fn future_read_is_internal() {
    let rep = check_text(include_str!("../../../fuzz/regressions/future-read.jsonl"));
    assert!(
        names(&rep).iter().any(|n| n == "internal"),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}
