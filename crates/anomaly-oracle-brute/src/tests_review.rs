//! Pinned verdicts for the 2026-12-14 soundness review findings
//! (ADR 0011 and the read-uncommitted limitation in `SOUNDNESS.md`).

use crate::build::{HistoryBuilder, ap, ins, r};
use crate::tests_basic::{RC, RR, RU, SER, SI, SSSER, SSSI, expect, setup};
use anomaly_history::{Family, OpType};

#[test]
fn review_c2_empty_point_read_gives_a_predicate_anti_dependency() {
    // R reads row 1 as missing, T inserts row 1 and appends to row 2, R
    // reads row 2 with T's append. R -rw-> T (predicate-tagged, ADR 0011)
    // and T -wr-> R: G-single-predicate, allowed by repeatable-read
    // (lock-based PL-2.99 can execute it), forbidden from SI up.
    let mut b = HistoryBuilder::new(Family::D);
    b.txn(0, OpType::Ok, vec![ins(2, 1, 0, 2)]);
    let rd = vec![r(1, &[]), r(2, &[1, 3])];
    let wr = vec![ins(1, 2, 0, 1), ap(2, 3)];
    b.invoke(1, 1, &rd);
    b.invoke(2, 2, &wr);
    b.complete(2, 2, OpType::Ok, wr);
    b.complete(1, 1, OpType::Ok, rd);
    expect(&b.build(), &[RU, RC, RR]);
}

#[test]
fn review_c3_strong_session_models_ignore_process_order() {
    // Process 1 appends on session 1, then reads the old version on
    // session 2; a later reader sees the append. Only real time orders
    // the two transactions of process 1 for the strong-session models
    // (ADR 0011), so only strict serializable rejects the stale read.
    let mut b = setup(1);
    let w = vec![ap(1, 2)];
    b.invoke(1, 1, &w);
    b.complete(1, 1, OpType::Ok, w);
    let s = vec![r(1, &[1])];
    b.invoke(1, 2, &s);
    b.complete(1, 2, OpType::Ok, s);
    b.txn(2, OpType::Ok, vec![r(1, &[1, 2])]);
    expect(&b.build(), &[RU, RC, RR, SI, SER, SSSI, SSSER]);
}

#[test]
fn review_c1b_rolled_back_dirty_write_is_a_known_limitation() {
    // Legal at read-uncommitted: T's append 3 is applied, R reads [1, 3],
    // T rolls back, U appends 2 and reads [1, 2]. The oracle keeps one
    // chain per row, so the two traces are incompatible and it answers
    // inconsistent for every model. Pinned so a fix is noticed
    // (`SOUNDNESS.md`, limitations at read-uncommitted).
    let mut b = setup(1);
    b.invoke(1, 1, &[ap(1, 3)]);
    b.txn(2, OpType::Ok, vec![r(1, &[1, 3])]);
    b.txn(3, OpType::Ok, vec![ap(1, 2), r(1, &[1, 2])]);
    expect(&b.build(), &[]);
}
