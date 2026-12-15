//! Histories from the independent soundness review (2026-12-14) and ADR
//! 0011: a dirty read that breaks a row's version order, empty point
//! reads and session order.
#![allow(clippy::unwrap_used)]

mod common;

use anomaly_history::io::History;
use anomaly_history::{AggFn, Family, OpType, Verdict};
use common::*;

fn has(r: &anomaly_history::Report, name: &str) -> bool {
    names(r).iter().any(|n| n == name)
}

/// Set the session of op `i` (the builder uses the process as session).
fn session(h: &mut History, i: usize, s: u32) {
    h.ops[i].session = s;
}

/// Review case c1b. T0 inserts row 1 with attr 5; T1 (info) appends 3;
/// T2 reads [1, 3] and counts attr >= 5 as 1; T3 appends 2 and reads
/// [1, 2]. A legal read-uncommitted schedule: T0 commits, T1 appends 3
/// uncommitted, T2 dirty-reads [1, 3] and counts row 1 (attr 5 in every
/// version), T1 aborts (its ack is lost, so info), T3 appends 2, reads
/// [1, 2] and commits. The row's version order is broken by the sibling
/// traces, and the COUNT must still be allowed to have counted it. The
/// brute-force oracle cannot judge this shape (it does not model an
/// applied-then-rolled-back dirty write), so this test rests on the hand
/// schedule above.
#[test]
fn count_over_a_row_with_a_dirty_sibling_trace() {
    let mut b = B::new(Family::A);
    b.ok(0, &[ins(1, 1, 5)]);
    let t1 = [ap(1, 3)];
    b.begin(1, &t1);
    b.ok(2, &[r(1, &[1, 3]), agg(ge(5), AggFn::Count, "1")]);
    b.ok(3, &[ap(1, 2), r(1, &[1, 2])]);
    b.end(1, OpType::Info, &t1);
    let rep = run(&b.history());
    assert!(has(&rep, "G1a"), "{:?}", names(&rep));
    assert!(!has(&rep, "aggregate-mismatch"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
}

/// A COUNT larger than every row, broken ones included, stays a bug.
#[test]
fn count_beyond_broken_rows_is_aggregate_mismatch() {
    let mut b = B::new(Family::A);
    b.ok(0, &[ins(1, 1, 5)]);
    let t1 = [ap(1, 3)];
    b.begin(1, &t1);
    b.ok(2, &[r(1, &[1, 3]), agg(ge(5), AggFn::Count, "2")]);
    b.ok(3, &[ap(1, 2), r(1, &[1, 2])]);
    b.end(1, OpType::Info, &t1);
    let rep = run(&b.history());
    assert!(has(&rep, "aggregate-mismatch"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}

/// Review case c2, ADR 0011 part 1. T1 reads row 1 as missing and row 2
/// as [1, 3]; T2 inserted row 1 and appended 3 to row 2. The empty point
/// read is a predicate read, so the cycle is G-single-predicate: allowed
/// by repeatable read (long item locks, short range locks), forbidden by
/// snapshot isolation.
#[test]
fn empty_point_read_is_a_predicate_anti_dependency() {
    let mut b = B::new(Family::D);
    b.ok(0, &[ins(2, 1, 0)]);
    let t1 = [r(1, &[]), r(2, &[1, 3])];
    let t2 = [ins(1, 2, 0), ap(2, 3)];
    b.begin(1, &t1).begin(2, &t2);
    b.end(2, OpType::Ok, &t2).end(1, OpType::Ok, &t1);
    let rep = run(&b.history());
    assert!(has(&rep, "G-single-predicate"), "{:?}", names(&rep));
    assert!(!has(&rep, "G-single"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "repeatable-read"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "snapshot-isolation"), Verdict::Inconsistent);
}

/// Review case c3, ADR 0011 part 2. Process 1 appends 2 on session 1,
/// then reads the stale [1] on session 2. Session guarantees relate one
/// session only, so only strict serializable rules it out.
#[test]
fn process_order_across_sessions_is_not_session_order() {
    let mut b = B::new(Family::D);
    b.ok(0, &[ins(1, 1, 0)]);
    b.ok(1, &[ap(1, 2)]);
    b.ok(1, &[r(1, &[1])]);
    b.ok(2, &[r(1, &[1, 2])]);
    let mut h = b.history();
    for (i, s) in [
        (0, 0),
        (1, 0),
        (2, 1),
        (3, 1),
        (4, 2),
        (5, 2),
        (6, 3),
        (7, 3),
    ] {
        session(&mut h, i, s);
    }
    let rep = run(&h);
    for m in [
        "serializable",
        "strong-session-snapshot-isolation",
        "strong-session-serializable",
    ] {
        assert_eq!(
            verdict(&rep, m),
            Verdict::Consistent,
            "{m}: {:?}",
            names(&rep)
        );
    }
    assert_eq!(verdict(&rep, "strict-serializable"), Verdict::Inconsistent);
}

/// The same stale read within one session stays forbidden by the
/// strong-session models.
#[test]
fn stale_read_in_one_session_is_forbidden() {
    let mut b = B::new(Family::D);
    b.ok(0, &[ins(1, 1, 0)]);
    b.ok(1, &[ap(1, 2)]);
    b.ok(1, &[r(1, &[1])]);
    b.ok(2, &[r(1, &[1, 2])]);
    let rep = run(&b.history());
    let m = "strong-session-snapshot-isolation";
    assert_eq!(verdict(&rep, m), Verdict::Inconsistent, "{:?}", names(&rep));
}

/// Evidence C2: T1 appends to row 2, which does not exist yet, so the
/// append changes nothing, and T1 then reads row 2 as missing. The read
/// result proves the append did not apply, so the read sees the database
/// and gets external edges: with T2 inserting row 2 and reading row 1
/// before T1's append to it, the two anti-dependencies form a cycle that
/// serializable forbids.
#[test]
fn read_after_an_own_update_that_did_not_apply_is_external() {
    let mut b = B::new(Family::D);
    b.ok(0, &[ins(1, 1, 0)]);
    let t1 = [ap(2, 10), r(2, &[]), ap(1, 11)];
    let t2 = [ins(2, 20, 0), r(1, &[1])];
    b.begin(1, &t1).begin(2, &t2);
    b.end(1, OpType::Ok, &t1).end(2, OpType::Ok, &t2);
    b.ok(3, &[r(1, &[1, 11]), r(2, &[20])]);
    let rep = run(&b.history());
    assert!(has(&rep, "G2"), "{:?}", names(&rep));
    assert!(!has(&rep, "internal"), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "repeatable-read"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "serializable"), Verdict::Inconsistent);
}

/// An own insert leaves its token and an own delete may leave the
/// tombstone (read as `[]`); a read that shows an own token sees the
/// transaction's write. Those reads stay internal, so the same shape gives
/// no cycle.
#[test]
fn reads_after_own_inserts_and_deletes_stay_internal() {
    for (own, seen) in [
        (vec![ins(2, 10, 0)], vec![10]),
        (vec![ap(2, 10)], vec![20, 10]),
        (vec![del(2, 10)], vec![]),
    ] {
        let mut b = B::new(Family::A);
        b.ok(0, &[ins(1, 1, 0)]);
        let mut t1 = own.clone();
        t1.push(r(2, &seen));
        t1.push(ap(1, 11));
        let t2 = [ins(2, 20, 0), r(1, &[1])];
        b.begin(1, &t1).begin(2, &t2);
        b.end(1, OpType::Ok, &t1).end(2, OpType::Ok, &t2);
        b.ok(3, &[r(1, &[1, 11])]);
        let rep = run(&b.history());
        assert!(!has(&rep, "G2"), "{:?}", names(&rep));
    }
}
