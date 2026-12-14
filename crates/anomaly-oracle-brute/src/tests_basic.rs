//! Pinned verdicts on hand-built item-level histories. Each test lists the
//! exact set of models the history is consistent with.

use crate::build::{HistoryBuilder, ap, del, ins, mv, r, r_unknown, ups};
use crate::{Model, OracleLimits, OracleVerdict, decide, decide_model};
use anomaly_history::io::History;
use anomaly_history::{Family, OpType};

pub(crate) const RU: &str = "read-uncommitted";
pub(crate) const RC: &str = "read-committed";
pub(crate) const RR: &str = "repeatable-read";
pub(crate) const SI: &str = "snapshot-isolation";
pub(crate) const SER: &str = "serializable";
pub(crate) const SSSI: &str = "strong-session-snapshot-isolation";
pub(crate) const SSSER: &str = "strong-session-serializable";
pub(crate) const STRICT: &str = "strict-serializable";
pub(crate) const ALL: &[&str] = &[RU, RC, RR, SI, SER, SSSI, SSSER, STRICT];

/// Assert that `h` is consistent with exactly the models in `ok` (and
/// decided, not `TooLarge`, for every model).
pub(crate) fn expect(h: &History, ok: &[&str]) {
    let mut got = Vec::new();
    for m in Model::ALL {
        let v = decide_model(h, m, &OracleLimits::default());
        assert_ne!(v, OracleVerdict::TooLarge, "{} too large", m.name());
        if v == OracleVerdict::Consistent {
            got.push(m.name());
        }
    }
    assert_eq!(got, ok, "history: {h:#?}");
}

/// A setup transaction (process 0) inserting rows `1..=n`, row `i` with
/// token `i`, `attr` 0 and weight exponent `i`.
pub(crate) fn setup(n: u64) -> HistoryBuilder {
    let mut b = HistoryBuilder::new(Family::D);
    b.txn(
        0,
        OpType::Ok,
        (1..=n)
            .map(|i| ins(i, i, 0, u32::try_from(i).unwrap()))
            .collect(),
    );
    b
}

#[test]
fn serial_history_is_consistent_with_everything() {
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![r(1, &[1]), ap(1, 2)]);
    b.txn(2, OpType::Ok, vec![r(1, &[1, 2]), mv(1, 3, 1)]);
    b.txn(3, OpType::Ok, vec![r(1, &[1, 2, 3])]);
    expect(&b.build(), ALL);
    assert_eq!(
        decide(&b.build(), "bogus", &OracleLimits::default()),
        OracleVerdict::UnknownModel
    );
}

#[test]
fn empty_history_is_consistent() {
    expect(&HistoryBuilder::new(Family::D).build(), ALL);
}

#[test]
fn lost_update_is_g_single() {
    let mut b = setup(1);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![r(1, &[1]), ap(1, 2)]),
            (OpType::Ok, vec![r(1, &[1]), ap(1, 3)]),
        ],
    );
    let without_final_read = b.build();
    b.txn(3, OpType::Ok, vec![r(1, &[1, 2, 3])]);
    expect(&b.build(), &[RU, RC]);
    // The order of the two appends is unknown; both orders are cycles.
    expect(&without_final_read, &[RU, RC]);
}

#[test]
fn item_write_skew_is_allowed_by_si_only() {
    let mut b = setup(2);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![r(1, &[1]), r(2, &[2]), ap(1, 3)]),
            (OpType::Ok, vec![r(1, &[1]), r(2, &[2]), ap(2, 4)]),
        ],
    );
    b.txn(3, OpType::Ok, vec![r(1, &[1, 3]), r(2, &[2, 4])]);
    expect(&b.build(), &[RU, RC, SI, SSSI]);
}

#[test]
fn aborted_read_is_g1a() {
    let mut b = HistoryBuilder::new(Family::D);
    b.txn(1, OpType::Fail, vec![ins(1, 1, 0, 1)]);
    b.txn(2, OpType::Ok, vec![r(1, &[1])]);
    expect(&b.build(), &[RU]);
}

#[test]
fn intermediate_read_is_g1b() {
    let mut b = HistoryBuilder::new(Family::D);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ins(1, 1, 0, 1), ap(1, 2)]),
            (OpType::Ok, vec![r(1, &[1])]),
        ],
    );
    expect(&b.build(), &[RU]);
    // Reading the final version, with the intermediate token as a prefix
    // element, is not an intermediate read.
    let mut b = HistoryBuilder::new(Family::D);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ins(1, 1, 0, 1), ap(1, 2)]),
            (OpType::Ok, vec![r(1, &[1, 2])]),
        ],
    );
    expect(&b.build(), ALL);
}

#[test]
fn long_fork_is_g_nonadjacent() {
    let mut b = setup(2);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ap(1, 3)]),
            (OpType::Ok, vec![ap(2, 4)]),
            (OpType::Ok, vec![r(1, &[1, 3]), r(2, &[2])]),
            (OpType::Ok, vec![r(1, &[1]), r(2, &[2, 4])]),
        ],
    );
    expect(&b.build(), &[RU, RC]);
}

#[test]
fn stale_read_after_completed_write_breaks_only_strict() {
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ap(1, 2)]);
    b.txn(2, OpType::Ok, vec![r(1, &[1])]);
    expect(&b.build(), &[RU, RC, RR, SI, SER, SSSI, SSSER]);
}

#[test]
fn stale_read_in_one_process_breaks_session_models() {
    // All on process 1. Were the append a no-op, it would have read the row
    // missing, before the insert that precedes it in process order.
    let mut b = HistoryBuilder::new(Family::D);
    b.txn(1, OpType::Ok, vec![ins(1, 1, 0, 1)]);
    b.txn(1, OpType::Ok, vec![ap(1, 2)]);
    b.txn(1, OpType::Ok, vec![r(1, &[1])]);
    expect(&b.build(), &[RU, RC, RR, SI, SER]);
    // With the insert on another process the append may have been a no-op
    // that ran first: only real time rules that out.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ap(1, 2)]);
    b.txn(1, OpType::Ok, vec![r(1, &[1])]);
    expect(&b.build(), &[RU, RC, RR, SI, SER, SSSI, SSSER]);
}

#[test]
fn own_write_must_be_visible() {
    let mut b = HistoryBuilder::new(Family::D);
    b.txn(1, OpType::Ok, vec![ins(1, 1, 0, 1), ap(1, 2), r(1, &[1])]);
    expect(&b.build(), &[]);
    // An update that found no row (it ran before the insert) followed by a
    // read that sees the row is fine under read committed: the insert
    // committed between the two statements.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ap(1, 2), r(1, &[1])]);
    expect(&b.build(), &[RU, RC]);
    let mut b = setup(1);
    b.txn(
        1,
        OpType::Ok,
        vec![ap(1, 2), r(1, &[1, 2]), del(1, 3), r(1, &[])],
    );
    expect(&b.build(), ALL);
}

#[test]
fn incompatible_and_unknown_traces_are_definite_bugs() {
    let mut b = setup(1);
    b.concurrent(
        1,
        vec![(OpType::Ok, vec![ap(1, 2)]), (OpType::Ok, vec![ap(1, 3)])],
    );
    b.txn(3, OpType::Ok, vec![r(1, &[1, 2])]);
    b.txn(4, OpType::Ok, vec![r(1, &[1, 3])]);
    expect(&b.build(), &[]);
    // Token 9 was never written.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![r(1, &[1, 9])]);
    expect(&b.build(), &[]);
    // A trace must start with the insert.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ap(1, 2)]);
    b.txn(2, OpType::Ok, vec![r(1, &[2, 1])]);
    expect(&b.build(), &[]);
    // A duplicate token in a trace.
    let mut b = setup(1);
    b.txn(2, OpType::Ok, vec![r(1, &[1, 1])]);
    expect(&b.build(), &[]);
    // Two writes with one token break the unique-token assumption.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ap(1, 1)]);
    expect(&b.build(), &[]);
}

#[test]
fn info_writer_observed_counts_as_committed() {
    let mut b = setup(1);
    b.txn(1, OpType::Info, vec![ap(1, 2)]);
    b.txn(2, OpType::Ok, vec![r(1, &[1, 2])]);
    expect(&b.build(), ALL);
    let mut b = setup(1);
    b.invoke(1, 1, &[ap(1, 2)]); // never completes
    b.txn(2, OpType::Ok, vec![r(1, &[1, 2])]);
    expect(&b.build(), ALL);
    let mut b = setup(1);
    b.txn(1, OpType::Fail, vec![ap(1, 2)]);
    b.txn(2, OpType::Ok, vec![r(1, &[1, 2])]);
    expect(&b.build(), &[RU]);
}

#[test]
fn deletes_and_missing_rows() {
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![del(1, 2)]);
    b.txn(2, OpType::Ok, vec![r(1, &[])]);
    expect(&b.build(), ALL);
    // Nothing may follow a tombstone, and a tombstone is never returned.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![del(1, 2)]);
    b.txn(2, OpType::Ok, vec![r(1, &[1, 2])]);
    expect(&b.build(), &[]);
    // A second insert of a live row cannot commit.
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ins(1, 2, 0, 1)]);
    expect(&b.build(), &[]);
    // An append to a row that was never inserted is a no-op.
    let mut b = HistoryBuilder::new(Family::D);
    b.txn(1, OpType::Ok, vec![ap(1, 1), r(1, &[])]);
    expect(&b.build(), ALL);
}

#[test]
fn noop_update_reads_the_missing_row() {
    // T1's update found no row, so it ran before the insert; under strict
    // serializability the insert completed first, so the update must have
    // been applied, and nobody saw its token.
    let mut b = HistoryBuilder::new(Family::D);
    b.txn(1, OpType::Ok, vec![ins(1, 1, 0, 1)]);
    b.txn(2, OpType::Ok, vec![ap(1, 2)]);
    b.txn(3, OpType::Ok, vec![r(1, &[1])]);
    expect(&b.build(), &[RU, RC, RR, SI, SER, SSSI, SSSER]);
}

#[test]
fn upserts() {
    let mut b = HistoryBuilder::new(Family::A);
    b.txn(1, OpType::Ok, vec![ups(1, 1, 0, 1, Some(&[1]))]);
    b.txn(2, OpType::Ok, vec![ups(1, 2, 1, 1, Some(&[1, 2]))]);
    b.txn(3, OpType::Ok, vec![r(1, &[1, 2])]);
    expect(&b.build(), ALL);
    // The trace after an upsert must end with its own token.
    let mut b = HistoryBuilder::new(Family::A);
    b.txn(1, OpType::Ok, vec![ins(1, 1, 0, 1)]);
    b.txn(2, OpType::Ok, vec![ups(1, 2, 1, 1, Some(&[1]))]);
    expect(&b.build(), &[]);
    // Lost update through upserts.
    let mut b = setup(1);
    b.concurrent(
        1,
        vec![
            (OpType::Ok, vec![ups(1, 2, 0, 1, Some(&[1, 2]))]),
            (OpType::Ok, vec![ups(1, 3, 0, 1, Some(&[1, 3]))]),
        ],
    );
    expect(&b.build(), &[]);
}

#[test]
fn unknown_read_results_still_read_something() {
    let mut b = setup(1);
    b.txn(1, OpType::Ok, vec![ap(1, 2)]);
    b.txn(2, OpType::Ok, vec![r_unknown(1), r(1, &[1, 2])]);
    expect(&b.build(), ALL);
}

#[test]
fn limits_give_too_large() {
    let mut b = setup(1);
    b.concurrent(1, (2..8).map(|t| (OpType::Ok, vec![ap(1, t)])).collect());
    let h = b.build();
    let tiny = OracleLimits {
        max_completions: 3,
        max_txns: 12,
    };
    assert_eq!(decide(&h, SER, &tiny), OracleVerdict::TooLarge);
    let few = OracleLimits {
        max_completions: 1000,
        max_txns: 2,
    };
    assert_eq!(decide(&h, SER, &few), OracleVerdict::TooLarge);
}
