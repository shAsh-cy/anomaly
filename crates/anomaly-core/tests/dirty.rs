//! Dirty reads, overlapping order and read-modify-write updates: the
//! histories behind the read-uncommitted and soundness-gate findings
//! (SPEC 3 and 4.1, ADR 0010).
#![allow(clippy::unwrap_used)]

mod common;

use anomaly_history::{AggFn, CycleBase, Family, NonCycle, OpType, OrderTag, Verdict};
use common::*;

fn has(r: &anomaly_history::Report, name: &str) -> bool {
    names(r).iter().any(|n| n == name)
}

fn all_consistent(r: &anomaly_history::Report) {
    for m in &r.models {
        assert_eq!(
            m.verdict,
            Verdict::Consistent,
            "{}: {:?}",
            m.model,
            names(r)
        );
    }
}

/// Two readers see sibling traces [1, 2] and [1, 3] where token 3 belongs
/// to a failed transaction: a dirty read, not an incompatible order.
#[test]
fn sibling_trace_of_a_failed_writer_is_g1a() {
    let mut b = B::new(Family::D);
    b.ok(1, &[ins(1, 1, 0)]).ok(2, &[ap(1, 2)]);
    let bad = [ap(1, 3)];
    b.begin(3, &bad);
    b.ok(4, &[r(1, &[1, 3])]);
    b.end(3, OpType::Fail, &bad);
    b.ok(5, &[r(1, &[1, 2])]);
    let rep = run(&b.history());
    assert!(has(&rep, "G1a"), "{:?}", names(&rep));
    assert!(!has(&rep, "incompatible-order"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
}

/// The same with an `info` writer that may have aborted.
#[test]
fn sibling_trace_of_an_info_writer_is_g1a() {
    let mut b = B::new(Family::D);
    b.ok(1, &[ins(1, 1, 0)]).ok(2, &[ap(1, 2)]);
    let maybe = [ap(1, 3)];
    b.begin(3, &maybe);
    b.ok(4, &[r(1, &[1, 3])]);
    b.end(3, OpType::Info, &maybe);
    b.ok(5, &[r(1, &[1, 2])]);
    let rep = run(&b.history());
    assert!(has(&rep, "G1a"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
}

/// Truly incompatible traces of committed writers stay a definite bug.
#[test]
fn sibling_traces_of_committed_writers_are_incompatible() {
    let mut b = B::new(Family::D);
    b.ok(1, &[ins(1, 1, 0)])
        .ok(2, &[ap(1, 2)])
        .ok(3, &[ap(1, 3)]);
    b.ok(4, &[r(1, &[1, 3])]).ok(5, &[r(1, &[1, 2])]);
    let rep = run(&b.history());
    assert!(has(&rep, "incompatible-order"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}

/// An `info` transaction inserting a row twice cannot have committed; the
/// reader saw its dirty insert. Not a duplicate element under RU.
#[test]
fn observed_info_with_two_inserts_is_g1a() {
    let mut b = B::new(Family::C);
    let t = [ins(1, 1, 0), ins(1, 2, 0)];
    b.begin(2, &t);
    b.ok(1, &[r(1, &[1])]);
    b.end(2, OpType::Info, &t);
    let rep = run(&b.history());
    assert!(!has(&rep, "duplicate-element"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
}

/// COUNT that includes a dirty insert of a failed transaction.
#[test]
fn count_of_a_dirty_insert_is_g1a_predicate() {
    let mut b = B::new(Family::B);
    let t = [ins(2, 1, 0)];
    b.begin(2, &t);
    b.ok(1, &[agg(ge(0), AggFn::Count, "1")]);
    b.end(2, OpType::Fail, &t);
    let rep = run(&b.history());
    assert!(
        single_class(&rep, NonCycle::G1aPredicate),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
}

/// A COUNT no write at all explains stays a definite bug.
#[test]
fn impossible_count_is_aggregate_mismatch() {
    let mut b = B::new(Family::B);
    b.ok(1, &[agg(ge(0), AggFn::Count, "1")]);
    let rep = run(&b.history());
    assert!(has(&rep, "aggregate-mismatch"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}

/// G0 through an `info` writer is not definite: it may have aborted.
#[test]
fn g0_needs_committed_transactions() {
    let mut b = B::new(Family::D);
    let (t1, t2) = ([ap(1, 1), ap(2, 2)], [ap(1, 3), ap(2, 4)]);
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(1, OpType::Ok, &t1)
        .end(2, OpType::Info, &t2);
    b.ok(3, &[r(1, &[1, 3]), r(2, &[4, 2])]);
    let rep = run(&b.history());
    assert!(
        !has_cycle(&rep, CycleBase::G0, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
}

/// Two overlapping transactions of one session: B may precede A.
#[test]
fn no_session_edge_between_overlapping_transactions() {
    let mut b = B::new(Family::E);
    let a = [ins(1, 1, 0)];
    let rb = [r(1, &[])];
    b.begin(1, &a);
    b.begin(2, &rb);
    b.end(2, OpType::Ok, &rb);
    b.end(1, OpType::Ok, &a);
    let mut h = b.history();
    for o in &mut h.ops {
        o.session = 1;
    }
    all_consistent(&run(&h));
}

/// After an unobserved append, the item read may miss the transaction's
/// own write below snapshot isolation: the append may have found no row.
#[test]
fn own_append_may_have_found_no_row() {
    let mut b = B::new(Family::D);
    let rt = [pr(ge(2), &[(1, &[1], 2)]), ap(1, 2), r(1, &[1])];
    b.begin(1, &[ins(1, 1, 2)]);
    b.begin(2, &rt);
    b.end(1, OpType::Ok, &[ins(1, 1, 2)]);
    b.end(2, OpType::Ok, &rt);
    let rep = run(&b.history());
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Consistent);
}

/// ADR 0010: T1's append lands between two writes of T2, so it read T2's
/// intermediate version: G1b, allowed only at read-uncommitted.
#[test]
fn update_over_an_intermediate_version_is_g1b() {
    let mut b = B::new(Family::C);
    let t1 = [mv(1, 1, 0), r(1, &[2, 1])];
    let t2 = [ins(1, 2, 0), mv(1, 3, 0)];
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(1, OpType::Ok, &t1)
        .end(2, OpType::Ok, &t2);
    let rep = run(&b.history());
    assert!(has(&rep, "G1b"), "{:?}", names(&rep));
    assert!(
        !has_cycle(&rep, CycleBase::G0, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
}

/// ADR 0010: an updating upsert keeps attr.
#[test]
fn updating_upsert_keeps_attr() {
    let mut b = B::new(Family::C);
    let mut u = ins(1, 2, 5);
    if let anomaly_history::Mop::Ins {
        tbl,
        id,
        tok,
        attr,
        wbit,
        grp,
    } = u
    {
        u = anomaly_history::Mop::Ups {
            tbl,
            id,
            tok,
            attr,
            wbit,
            grp,
            out: Some(vec![1, 2]),
        };
    }
    b.ok(1, &[ins(1, 1, 0)]).ok(2, &[u]);
    b.ok(3, &[pr(ge(0), &[(1, &[1, 2], 0)])]);
    all_consistent(&run(&b.history()));
}

fn single_class(r: &anomaly_history::Report, which: NonCycle) -> bool {
    r.anomalies
        .iter()
        .any(|a| a.class == anomaly_history::AnomalyClass::Single { which })
}

/// COUNT that includes a dirty move of a row only a failed transaction
/// inserted (soundness gate, random seed 113679).
#[test]
fn count_of_a_dirty_move_is_g1a_predicate() {
    let mut b = B::new(Family::A);
    let t = [ins(2, 1, 1), mv(2, 2, 0)];
    let mut p = ge(0);
    p.lo = None;
    p.hi = Some(0);
    p.grp = Some(0);
    b.begin(2, &t);
    b.ok(1, &[agg(p, AggFn::Count, "1")]);
    b.end(2, OpType::Fail, &t);
    let rep = run(&b.history());
    assert!(!has(&rep, "aggregate-mismatch"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
}
