//! Pinned verdicts on predicate reads and aggregates, and the
//! counterexamples and tricky cases of `docs/theory/SOUNDNESS.md` (named
//! `h1_` to `h8_`).

use crate::build::{HistoryBuilder, agg, ap, del, ge, ins, le, mv, pr, r, ups};
use crate::tests_basic::{ALL, RC, RR, RU, expect, setup};
use anomaly_history::{AggFn, Family, Mop, OpType};

#[test]
fn phantom_write_skew_is_allowed_by_si_and_rr() {
    let mut b = HistoryBuilder::new(Family::A);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![pr(ge(1), &[]), ins(1, 1, 1, 1)]),
            (OpType::Ok, vec![pr(ge(1), &[]), ins(2, 2, 1, 2)]),
        ],
    );
    expect(
        &b.build(),
        &[RU, RC, RR, crate::tests_basic::SI, crate::tests_basic::SSSI],
    );
}

#[test]
fn predicate_mismatch_is_inconsistent_with_everything() {
    // Returned row does not satisfy the predicate.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![pr(ge(1), &[(1, &[1], 0)])]);
    expect(&b.build(), &[]);
    // Returned attr differs from the version's attr.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![pr(ge(0), &[(1, &[1], 1)])]);
    expect(&b.build(), &[]);
    // A predicate read must see the transaction's own insert.
    let mut b = HistoryBuilder::new(Family::A);
    b.txn(1, OpType::Ok, vec![ins(1, 1, 0, 1), pr(ge(0), &[])]);
    expect(&b.build(), &[]);
    // A returned row that no write created, and a duplicate row.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![pr(ge(0), &[(7, &[1], 0)])]);
    expect(&b.build(), &[]);
    let mut b = setup(1);
    b.txn(
        1,
        OpType::Ok,
        vec![pr(ge(0), &[(1, &[1], 0), (1, &[1], 0)])],
    );
    expect(&b.build(), &[]);
}

#[test]
fn predicate_aborted_read() {
    let mut b = HistoryBuilder::new(Family::A);
    b.txn(1, OpType::Fail, vec![ins(1, 1, 1, 1)]);
    b.txn(2, OpType::Ok, vec![pr(ge(1), &[(1, &[1], 1)])]);
    expect(&b.build(), &[RU]);
}

#[test]
fn unobserved_write_placement_explains_an_aggregate() {
    // Only T1's unobserved move can make row 1 match.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![mv(1, 2, 1)]);
    b.txn(2, OpType::Ok, vec![agg(ge(1), AggFn::Count, "1")]);
    expect(&b.build(), ALL);
    let mut b = setup(1);
    b.txn(1, OpType::Info, vec![mv(1, 2, 1)]);
    b.txn(2, OpType::Ok, vec![agg(ge(1), AggFn::Count, "1")]);
    expect(&b.build(), ALL);
    // A failed move can explain it only as a dirty read.
    let mut b = setup(1);
    b.txn(1, OpType::Fail, vec![mv(1, 2, 1)]);
    b.txn(2, OpType::Ok, vec![agg(ge(1), AggFn::Count, "1")]);
    expect(&b.build(), &[RU]);
}

#[test]
fn aggregate_values() {
    let mut b = setup(2);
    b.txn(
        1,
        OpType::Ok,
        vec![agg(ge(0), AggFn::Sum, "6"), agg(ge(0), AggFn::Count, "2")],
    );
    expect(&b.build(), ALL);
    let mut b = setup(2);
    b.txn(1, OpType::Ok, vec![agg(ge(0), AggFn::Sum, "8")]);
    expect(&b.build(), &[]);
    let mut b = setup(2);
    b.txn(1, OpType::Ok, vec![agg(ge(0), AggFn::Count, "3")]);
    expect(&b.build(), &[]);
    let mut b = setup(2);
    b.txn(1, OpType::Ok, vec![agg(ge(0), AggFn::Sum, "six")]);
    expect(&b.build(), &[]);
}

#[test]
fn repeated_predicate_reads_must_agree_from_si_up() {
    let mut b = HistoryBuilder::new(Family::A);
    b.concurrent(
        1,
        vec![
            (
                OpType::Ok,
                vec![pr(ge(1), &[]), agg(ge(1), AggFn::Count, "1")],
            ),
            (OpType::Ok, vec![ins(1, 1, 1, 1)]),
        ],
    );
    expect(&b.build(), &[RU, RC, RR]);
}

#[test]
fn only_versions_that_change_the_matches_give_predicate_edges() {
    // T2 moves row 1 into the predicate: T1 -rw(pred)-> T2 -wr-> T1.
    let mut b = setup(2);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![mv(1, 3, 1), ap(2, 4)]),
            (OpType::Ok, vec![pr(ge(1), &[]), r(2, &[2, 4])]),
        ],
    );
    expect(&b.build(), &[RU, RC, RR]);
    // An append keeps row 1 outside the predicate: no predicate edge.
    let mut b = setup(2);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ap(1, 3), ap(2, 4)]),
            (OpType::Ok, vec![pr(ge(1), &[]), r(2, &[2, 4])]),
        ],
    );
    expect(&b.build(), ALL);
}

#[test]
fn h1_attr_follows_the_whole_trace() {
    // The version's last token is an append; its attr comes from the move.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![mv(1, 2, 1)]);
    b.txn(2, OpType::Ok, vec![ap(1, 3)]);
    b.txn(3, OpType::Ok, vec![pr(ge(1), &[(1, &[1, 2, 3], 1)])]);
    expect(&b.build(), ALL);
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![mv(1, 2, 1)]);
    b.txn(2, OpType::Ok, vec![ap(1, 3)]);
    b.txn(3, OpType::Ok, vec![pr(ge(0), &[(1, &[1, 2, 3], 0)])]);
    expect(&b.build(), &[]);
    // An upsert that updates keeps attr (ADR 0010): the row stays at 0.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ups(1, 2, 1, 1, Some(&[1, 2]))]);
    b.txn(2, OpType::Ok, vec![pr(ge(0), &[(1, &[1, 2], 0)])]);
    expect(&b.build(), ALL);
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ups(1, 2, 1, 1, Some(&[1, 2]))]);
    b.txn(2, OpType::Ok, vec![pr(ge(1), &[(1, &[1, 2], 1)])]);
    expect(&b.build(), &[]);
}

/// Rows 1 and 2 inserted by a completed setup transaction (process 0).
fn two_rows() -> HistoryBuilder {
    setup(2)
}

#[test]
fn h4_rw_edge_refuted_by_an_info_delete() {
    // Naive H4 + H8: row 1's only candidate is `absent`, so R -rw-> S, and
    // S -wr-> R through row 2: a G-single-predicate cycle. But the `info`
    // delete may have committed and R may have read its tombstone.
    let mut b = two_rows();
    b.concurrent(
        1,
        vec![
            (OpType::Info, vec![del(1, 3)]),
            (OpType::Ok, vec![pr(le(0), &[(2, &[2], 0)])]),
        ],
    );
    expect(&b.build(), ALL);
    // With a failed delete the cycle is real (read-uncommitted may still
    // read the uncommitted tombstone).
    let mut b = two_rows();
    b.concurrent(
        1,
        vec![
            (OpType::Fail, vec![del(1, 3)]),
            (OpType::Ok, vec![pr(le(0), &[(2, &[2], 0)])]),
        ],
    );
    expect(&b.build(), &[RU, RC, RR]);
}

#[test]
fn h4_rw_edge_refuted_by_an_unobserved_move() {
    let r_txn = vec![pr(ge(1), &[]), r(2, &[2, 4])];
    let mut b = two_rows();
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![mv(1, 3, 1), ap(2, 4)]),
            (OpType::Ok, vec![mv(1, 5, 0)]),
            (OpType::Ok, vec![r(1, &[1, 3])]),
            (OpType::Ok, r_txn.clone()),
        ],
    );
    // R read the version T3's unobserved move created after [1, 3].
    expect(&b.build(), ALL);
    // Without T3 the derived edge is right.
    let mut b = two_rows();
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![mv(1, 3, 1), ap(2, 4)]),
            (OpType::Ok, vec![r(1, &[1, 3])]),
            (OpType::Ok, r_txn),
        ],
    );
    expect(&b.build(), &[RU, RC, RR]);
}

#[test]
fn h4_wr_edge_needs_absent_in_the_candidates() {
    // If `absent` is dropped from row 1's candidates, lo is D's tombstone
    // and D =>wr R closes R -rw-> D (row 2). R may have run before I.
    let mut b = HistoryBuilder::new(Family::B);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ins(1, 1, 0, 1)]),
            (OpType::Ok, vec![ins(2, 2, 0, 2)]),
            (OpType::Ok, vec![del(1, 3), ap(2, 4)]),
            (OpType::Ok, vec![r(1, &[1])]),
            (OpType::Ok, vec![pr(le(0), &[(2, &[2], 0)])]),
        ],
    );
    expect(&b.build(), ALL);
}

#[test]
fn h6_sum_of_a_row_moved_by_an_unobserved_write() {
    let mut b = two_rows();
    b.txn(1, OpType::Ok, vec![mv(2, 3, 1)]);
    b.txn(2, OpType::Ok, vec![agg(ge(1), AggFn::Sum, "4")]);
    expect(&b.build(), ALL);
}

#[test]
fn h6_count_equal_to_known_relevant_rows_is_not_identifying() {
    let mut b = setup(3);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![mv(1, 4, 1), ap(3, 5)]),
            (OpType::Ok, vec![r(1, &[1, 4])]),
            (OpType::Ok, vec![mv(2, 6, 1)]),
            (OpType::Ok, vec![agg(ge(1), AggFn::Count, "1"), r(3, &[3])]),
        ],
    );
    expect(&b.build(), ALL);
    // Without the unobserved move of row 2 the count does identify row 1.
    let mut b = setup(3);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![mv(1, 4, 1), ap(3, 5)]),
            (OpType::Ok, vec![r(1, &[1, 4])]),
            (OpType::Ok, vec![agg(ge(1), AggFn::Count, "1"), r(3, &[3])]),
        ],
    );
    expect(&b.build(), &[RU, RC]);
}

#[test]
fn h7_postgres_read_committed_locking_read() {
    // R's locking read returns row 1 at T1's newer version and leaves out
    // row 2, which T1 moved into the predicate (re-check of the newest
    // version of rows matched in the statement snapshot).
    let mut b = HistoryBuilder::new(Family::A);
    b.txn(0, OpType::Ok, vec![ins(1, 1, 1, 1), ins(2, 2, 0, 2)]);
    let locking = Mop::Pr {
        tbl: 0,
        pred: ge(1),
        lock: true,
        out: Some(vec![anomaly_history::PredRow {
            id: 1,
            trace: vec![1, 3],
            attr: 1,
        }]),
    };
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ap(1, 3), mv(2, 4, 1)]),
            (OpType::Ok, vec![locking]),
        ],
    );
    expect(&b.build(), &[RU, RC, RR]);
}

#[test]
fn h8_observed_info_writer_need_not_commit_under_read_uncommitted() {
    // Assuming the observed `info` transaction committed gives a G0 cycle
    // T1 -ww-> I (row 1) -ww-> T1 (row 2); if it aborted, read-uncommitted
    // allows the dirty reads.
    let mut b = two_rows();
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ap(1, 3), ap(2, 6)]),
            (OpType::Info, vec![ap(1, 4), ap(2, 5)]),
        ],
    );
    b.txn(3, OpType::Ok, vec![r(1, &[1, 3, 4]), r(2, &[2, 5, 6])]);
    expect(&b.build(), &[RU]);
    // If the writer is `ok` the G0 cycle is real.
    let mut b = two_rows();
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ap(1, 3), ap(2, 6)]),
            (OpType::Ok, vec![ap(1, 4), ap(2, 5)]),
        ],
    );
    b.txn(3, OpType::Ok, vec![r(1, &[1, 3, 4]), r(2, &[2, 5, 6])]);
    expect(&b.build(), &[]);
}

#[test]
fn h6_membership_edge_needs_the_writers_final_token() {
    // Row 1 is [1, 3 (T), 6 (U), 5 (T)]: T's writes are interleaved with
    // U's. R's count matched row 1. The first matching version is T's
    // intermediate 3, but R may have read U's version 6; T's installed
    // version 5 does not change the matches, so there is no path T -> R,
    // and "T =>wr R" with R -rw-> T (row 2) is not a cycle. That matters
    // under read-uncommitted only: from read-committed up, U's move reads
    // T's intermediate version 3 (ADR 0010), which is G1b.
    let mut b = two_rows();
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![mv(1, 3, 1), ap(2, 4), mv(1, 5, 1)]),
            (OpType::Ok, vec![mv(1, 6, 1)]),
            (OpType::Ok, vec![r(1, &[1, 3, 6, 5])]),
            (OpType::Ok, vec![agg(ge(1), AggFn::Count, "1"), r(2, &[2])]),
        ],
    );
    expect(&b.build(), &[RU]);
}
