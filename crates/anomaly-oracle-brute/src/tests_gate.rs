//! Pinned verdicts for checker choices and soundness-gate findings
//! against `anomaly-core` (`docs/theory/SOUNDNESS.md`, last sections).

use crate::build::{HistoryBuilder, agg, ap, del, ge, ins, le, mv, pr, r};
use crate::tests_basic::{ALL, RC, RU, expect, setup};
use anomaly_history::{AggFn, Family, OpType};

#[test]
fn checker_choice_empty_read_is_absent_without_any_delete() {
    // R reads row 1 as [] and row 2 as T's append: R -rw-> T (T inserted
    // row 1) and T -wr-> R. With no delete of row 1 anywhere, [] can only
    // be `absent`, so the cycle is real. The empty read's anti-dependency
    // is predicate-tagged (ADR 0011), so repeatable-read allows it.
    let mut b = setup(2);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ins(3, 3, 0, 3), ap(2, 4)]),
            (OpType::Ok, vec![r(3, &[]), r(2, &[2, 4])]),
        ],
    );
    expect(&b.build(), &[RU, RC, crate::tests_basic::RR]);
    // An `info` delete of row 3 anywhere makes a tombstone readable.
    let mut b = setup(2);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ins(3, 3, 0, 3), ap(2, 4)]),
            (OpType::Info, vec![del(3, 5)]),
            (OpType::Ok, vec![r(3, &[]), r(2, &[2, 4])]),
        ],
    );
    expect(&b.build(), ALL);
}

#[test]
fn checker_choice_returned_row_gives_an_item_rw_edge() {
    // R returns row 1 as [1] and row 2 as [2, 4]; T appends 3 to row 1 and
    // 4 to row 2. The item anti-dependency R -rw-> T (row 1) with
    // T -wr-> R (row 2) is a G-single with an item edge, forbidden by
    // repeatable-read too. Neither append changes the matches, so there is
    // no predicate edge at all.
    let mut b = setup(2);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ap(1, 3), ap(2, 4)]),
            (
                OpType::Ok,
                vec![pr(ge(0), &[(1, &[1], 0), (2, &[2, 4], 0)])],
            ),
        ],
    );
    expect(&b.build(), &[RU, RC]);
}

#[test]
fn gate_finding_internal_after_unobserved_update() {
    // R's predicate read sees row 1, its append is never observed, its item
    // read sees [1]. Under RC the append may have found no row (each
    // statement may read any committed version, `absent` included), so the
    // missing own write is not a definite bug below SI.
    let mut b = HistoryBuilder::new(Family::D);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ins(1, 1, 2, 1)]),
            (
                OpType::Ok,
                vec![pr(ge(2), &[(1, &[1], 2)]), ap(1, 2), r(1, &[1])],
            ),
        ],
    );
    expect(&b.build(), &[RU, RC]);
}

#[test]
fn gate_finding_read_uncommitted_counts_dirty_inserts() {
    let mut b = HistoryBuilder::new(Family::B);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![agg(le(0), AggFn::Count, "1")]),
            (OpType::Fail, vec![ins(2, 1, 0, 2)]),
        ],
    );
    expect(&b.build(), &[RU]);
}

#[test]
fn gate_finding_session_order_needs_completion_before_invoke() {
    // Session 1 has two overlapping transactions: A (invoked first) inserts
    // row 1, B reads it as missing. B may precede A, so no session cycle.
    let mut b = HistoryBuilder::new(Family::E);
    let a = vec![ins(1, 1, 0, 1)];
    let rb = vec![r(1, &[])];
    b.invoke(1, 1, &a);
    b.invoke(2, 1, &rb);
    b.complete(2, 1, OpType::Ok, rb);
    b.complete(1, 1, OpType::Ok, a);
    expect(&b.build(), ALL);
}

#[test]
fn gate_finding_intermediate_versions_are_not_in_the_version_order() {
    // T2 inserts row 1 (token 2) and moves it (token 3); T1's move (token 1)
    // landed between them and T1 reads its own version [2, 1]. Adya orders
    // installed versions only (1 then 3), so ww is T1 -> T2 and there is no
    // G0. But T1's move read T2's intermediate version 2 (ADR 0010: updates
    // read the version they replace), which is G1b: allowed only at
    // read-uncommitted. The first oracle judged this consistent with every
    // model; no serial execution produces it.
    let mut b = HistoryBuilder::new(Family::C);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![mv(1, 1, 0), r(1, &[2, 1])]),
            (OpType::Ok, vec![ins(1, 2, 0, 1), mv(1, 3, 0)]),
        ],
    );
    expect(&b.build(), &[RU]);
}

#[test]
fn gate_finding_observed_info_with_two_inserts_aborted() {
    // Under read-uncommitted the reader saw the dirty first insert of a
    // transaction that cannot have committed (its second insert of the
    // same row fails).
    let mut b = HistoryBuilder::new(Family::C);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![r(1, &[1])]),
            (OpType::Info, vec![ins(1, 1, 0, 1), ins(1, 2, 0, 1)]),
        ],
    );
    expect(&b.build(), &[RU]);
}
