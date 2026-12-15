//! Hand-built histories with one planted anomaly each.
#![allow(clippy::unwrap_used)]

mod common;

use anomaly_core::narrate;
use anomaly_history::project::item_projection;
use anomaly_history::{
    AggFn, AnomalyClass, CycleBase, EdgeKind, EdgeSource, Family, NonCycle, OpType, OrderTag, Pred,
    RuleId, Verdict,
};
use common::*;

fn single(r: &anomaly_history::Report, which: NonCycle) -> bool {
    r.anomalies
        .iter()
        .any(|a| a.class == AnomalyClass::Single { which })
}

#[test]
fn g0_write_cycle() {
    let mut b = B::new(Family::D);
    let (t1, t2) = ([ap(1, 1), ap(2, 2)], [ap(1, 3), ap(2, 4)]);
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(1, OpType::Ok, &t1)
        .end(2, OpType::Ok, &t2);
    b.ok(3, &[r(1, &[1, 3]), r(2, &[4, 2])]);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::G0, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
    assert_eq!(rep.weakest_ruled_out.as_deref(), Some("read-uncommitted"));
}

#[test]
fn g1c_circular_information_flow() {
    let mut b = B::new(Family::D);
    let (t1, t2) = ([ap(1, 1), r(2, &[2])], [ap(2, 2), r(1, &[1])]);
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(1, OpType::Ok, &t1)
        .end(2, OpType::Ok, &t2);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::G1c, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
}

/// Read skew: T1 reads x before T2's write and y after it.
#[test]
fn g_single_read_skew() {
    let mut b = B::new(Family::D);
    b.ok(0, &[ap(1, 1), ap(2, 2)]);
    let (t1, t2) = ([r(1, &[1]), r(2, &[2, 4])], [ap(1, 3), ap(2, 4)]);
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(2, OpType::Ok, &t2)
        .end(1, OpType::Ok, &t1);
    b.ok(3, &[r(1, &[1, 3])]);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::GSingle, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "snapshot-isolation"), Verdict::Inconsistent);
    assert_eq!(rep.weakest_ruled_out.as_deref(), Some("repeatable-read"));
}

/// T1's predicate read misses T2's insert but T1 sees T2's other write.
#[test]
fn g_single_predicate() {
    let mut b = B::new(Family::A);
    b.ok(0, &[ins(2, 1, 0)]);
    let t1 = [pr(ge(1), &[]), r(2, &[1, 11])];
    let t2 = [ins(3, 10, 1), ap(2, 11)];
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(2, OpType::Ok, &t2)
        .end(1, OpType::Ok, &t1);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::GSinglePredicate, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "repeatable-read"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "snapshot-isolation"), Verdict::Inconsistent);
}

#[test]
fn g_nonadjacent() {
    let mut b = B::new(Family::D);
    b.ok(0, &[ap(1, 1), ap(3, 2)]);
    let t1 = [r(1, &[1]), r(4, &[40])];
    let t2 = [ap(1, 10), ap(2, 20)];
    let t3 = [r(2, &[20]), r(3, &[2])];
    let t4 = [ap(3, 30), ap(4, 40)];
    for (p, t) in [(1, &t1[..]), (2, &t2), (3, &t3), (4, &t4)] {
        b.begin(p, t);
    }
    for (p, t) in [(2, &t2[..]), (4, &t4), (1, &t1), (3, &t3)] {
        b.end(p, OpType::Ok, t);
    }
    b.ok(5, &[r(1, &[1, 10]), r(3, &[2, 30])]);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::GNonadjacent, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "snapshot-isolation"), Verdict::Inconsistent);
    // Adya PL-2.99 forbids every cycle whose anti-dependencies are item-tagged.
    assert_eq!(verdict(&rep, "repeatable-read"), Verdict::Inconsistent);
}

/// Write skew on items.
#[test]
fn g2_item_write_skew() {
    let mut b = B::new(Family::D);
    b.ok(0, &[ap(1, 1), ap(2, 2)]);
    let t1 = [r(1, &[1]), r(2, &[2]), ap(1, 3)];
    let t2 = [r(1, &[1]), r(2, &[2]), ap(2, 4)];
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(1, OpType::Ok, &t1)
        .end(2, OpType::Ok, &t2);
    b.ok(3, &[r(1, &[1, 3]), r(2, &[2, 4])]);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::G2Item, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "snapshot-isolation"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "repeatable-read"), Verdict::Inconsistent);
    assert_eq!(verdict(&rep, "serializable"), Verdict::Inconsistent);
}

fn phantom() -> anomaly_history::io::History {
    let mut b = B::new(Family::A);
    let t1 = [pr(ge(1), &[]), ins(1, 1, 1)];
    let t2 = [pr(ge(1), &[]), ins(2, 2, 1)];
    b.begin(1, &t1)
        .begin(2, &t2)
        .end(1, OpType::Ok, &t1)
        .end(2, OpType::Ok, &t2);
    b.history()
}

/// The headline example: phantom write skew under snapshot isolation.
#[test]
fn g2_phantom_write_skew() {
    let h = phantom();
    let rep = run(&h);
    assert!(
        has_cycle(&rep, CycleBase::G2, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "snapshot-isolation"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "repeatable-read"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "serializable"), Verdict::Inconsistent);
    assert_eq!(rep.weakest_ruled_out.as_deref(), Some("serializable"));
    let a = rep.anomalies.iter().find(|a| a.name == "G2").unwrap();
    for e in &a.edges {
        assert_eq!((e.kind, e.source), (EdgeKind::Rw, EdgeSource::Predicate));
        assert_eq!(e.proof.rule, RuleId::H4Hi);
        assert_eq!(e.proof.candidates, Some((0, 0)));
    }
    let text = narrate(&rep, a.id).unwrap();
    assert!(text.contains("did not return row"), "{text}");
    let item = run(&item_projection(&h).unwrap());
    assert!(
        !item
            .anomalies
            .iter()
            .any(|a| matches!(a.class, AnomalyClass::Cycle { .. })),
        "{:?}",
        names(&item)
    );
}

/// Stale read: T2 starts after T1 committed but misses its write. (A
/// stale empty read would be predicate-tagged, ADR 0011.)
#[test]
fn realtime_and_process_variants() {
    let mut b = B::new(Family::D);
    b.ok(4, &[ap(1, 1)]);
    b.ok(1, &[ap(1, 2)]);
    b.ok(2, &[r(1, &[1])]);
    b.ok(3, &[r(1, &[1, 2])]);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::GSingle, OrderTag::Realtime),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "serializable"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "strict-serializable"), Verdict::Inconsistent);
    // Same process and session (the builder uses one id for both).
    let mut b = B::new(Family::D);
    b.ok(4, &[ap(1, 1)]);
    b.ok(1, &[ap(1, 2)]);
    b.ok(1, &[r(1, &[1])]);
    b.ok(3, &[r(1, &[1, 2])]);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::GSingle, OrderTag::Process),
        "{:?}",
        names(&rep)
    );
    assert_eq!(
        verdict(&rep, "strong-session-serializable"),
        Verdict::Inconsistent
    );
}

#[test]
fn aborted_and_intermediate_reads() {
    let mut b = B::new(Family::D);
    let f = [ap(1, 1)];
    b.begin(1, &f).end(1, OpType::Fail, &f);
    b.ok(2, &[ap(2, 5), ap(2, 6)]);
    b.ok(3, &[r(1, &[1]), r(2, &[5])]);
    let rep = run(&b.history());
    assert!(single(&rep, NonCycle::G1a), "{:?}", names(&rep));
    assert!(single(&rep, NonCycle::G1b), "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "read-committed"), Verdict::Inconsistent);
    let mut b = B::new(Family::A);
    let f = [ins(1, 1, 5)];
    b.begin(1, &f).end(1, OpType::Fail, &f);
    b.ok(2, &[pr(ge(1), &[(1, &[1], 5)])]);
    assert!(single(&run(&b.history()), NonCycle::G1aPredicate));
}

#[test]
fn internal_anomalies() {
    let mut b = B::new(Family::A);
    b.ok(1, &[ins(1, 1, 0), r(1, &[2])]);
    b.ok(2, &[ins(2, 3, 5), pr(ge(1), &[])]);
    let rep = run(&b.history());
    let n = rep
        .anomalies
        .iter()
        .filter(|a| {
            a.class
                == AnomalyClass::Single {
                    which: NonCycle::Internal,
                }
        })
        .count();
    assert_eq!(n, 2, "{:?}", names(&rep));
    let mut b = B::new(Family::A);
    b.ok(1, &[ins(1, 1, 5)]);
    // Format 2: aggregates carry `grp`, so the predicate read names it too.
    let p = Pred {
        grp: Some(0),
        ..ge(1)
    };
    b.ok(2, &[pr(p, &[(1, &[1], 5)]), agg(p, AggFn::Count, "0")]);
    let rep = run(&b.history());
    assert!(
        single(&rep, NonCycle::InternalPredicate),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "repeatable-read"), Verdict::Consistent);
    assert_eq!(verdict(&rep, "snapshot-isolation"), Verdict::Inconsistent);
}

#[test]
fn predicate_and_aggregate_mismatch() {
    let mut b = B::new(Family::A);
    b.ok(1, &[ins(1, 1, 0), ins(2, 2, 0)]);
    b.ok(2, &[pr(ge(1), &[(1, &[1], 0)])]);
    b.ok(3, &[pr(ge(0), &[(2, &[2], 7)])]);
    b.ok(4, &[agg(ge(0), AggFn::Sum, "8")]);
    b.ok(5, &[agg(ge(0), AggFn::Count, "3")]);
    let rep = run(&b.history());
    let pm = rep
        .anomalies
        .iter()
        .filter(|a| a.name == "predicate-mismatch")
        .count();
    assert_eq!(pm, 2, "{:?}", names(&rep));
    let am = rep
        .anomalies
        .iter()
        .filter(|a| a.name == "aggregate-mismatch")
        .count();
    assert_eq!(am, 2, "{:?}", names(&rep));
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}

#[test]
fn order_and_lifecycle_violations() {
    let mut b = B::new(Family::D);
    b.ok(1, &[ap(1, 1), ap(1, 2)]);
    b.ok(2, &[r(1, &[1, 2])]);
    b.ok(3, &[r(1, &[2, 1])]);
    b.ok(4, &[ap(2, 3)]);
    b.ok(5, &[r(2, &[3, 3])]);
    let rep = run(&b.history());
    assert!(
        single(&rep, NonCycle::IncompatibleOrder),
        "{:?}",
        names(&rep)
    );
    assert!(
        single(&rep, NonCycle::DuplicateElement),
        "{:?}",
        names(&rep)
    );
    let mut b = B::new(Family::A);
    b.ok(1, &[ins(1, 1, 0)]);
    b.ok(2, &[ap(1, 2)]);
    b.ok(3, &[r(1, &[2])]);
    b.ok(4, &[ins(2, 3, 0), del(2, 4)]);
    b.ok(5, &[ap(3, 5), del(3, 6)]);
    b.ok(6, &[r(3, &[5, 6, 7])]);
    let rep = run(&b.history());
    let lv = rep
        .anomalies
        .iter()
        .filter(|a| a.name == "lifecycle-violation")
        .count();
    assert_eq!(lv, 2, "{:?}", names(&rep));
}

#[test]
fn h6_aggregate_edges() {
    // T2 sums rows with attr >= 1 and counts row 1 but not row 2 (attr 1
    // after T3's move), so it read row 2 before T3, yet it saw T3's append.
    let mut b = B::new(Family::A);
    b.ok(1, &[ins(1, 1, 1), ins(2, 2, 0)]);
    let t2 = [agg(ge(1), AggFn::Sum, "2"), r(1, &[1, 4])];
    let t3 = [mv(2, 3, 1), ap(1, 4)];
    b.begin(2, &t2)
        .begin(3, &t3)
        .end(3, OpType::Ok, &t3)
        .end(2, OpType::Ok, &t2);
    b.ok(4, &[r(2, &[2, 3])]);
    let rep = run(&b.history());
    assert!(
        has_cycle(&rep, CycleBase::GSinglePredicate, OrderTag::None),
        "{:?}",
        names(&rep)
    );
    let a = rep
        .anomalies
        .iter()
        .find(|a| a.name == "G-single-predicate")
        .unwrap();
    assert!(a.edges.iter().any(|e| e.proof.rule == RuleId::H6));
    assert!(rep.counts.predicate_edges >= 2, "{:?}", rep.counts);
}
