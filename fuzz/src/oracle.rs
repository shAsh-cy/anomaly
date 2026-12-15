//! The checker against the brute-force oracle on one history.
//!
//! A soundness violation (R2, a P0 bug) is a model the checker calls
//! inconsistent while the oracle finds a consistent completion. Oracle
//! answers `TooLarge` and `UnknownModel` decide nothing and are skipped,
//! as in `anomaly_oracle_brute::soundness`.

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::{Mop, OpType, Token, Verdict};
use anomaly_oracle_brute::{Model, OracleLimits, OracleVerdict, decide_model};
use std::collections::{BTreeMap, BTreeSet};

/// Search steps given to the checker per history.
pub const STEP_BUDGET: u64 = 20_000;

/// Oracle completions per execution, shared by the models the checker
/// rules out (at least [`MIN_PER_MODEL`] each). The oracle builds a DSG
/// per completion by plain depth-first search, a few hundred microseconds
/// each natively, so the default bound (2,000,000) would take minutes per
/// input. A model that needs more completions is `TooLarge` and skipped.
pub const TOTAL_COMPLETIONS: u64 = 4_000;
/// Smallest completion bound given to one model.
pub const MIN_PER_MODEL: u64 = 500;
/// Transaction bound: the oracle's default.
pub const MAX_TXNS: usize = 12;
/// Most writes to one row in a history given to the oracle.
pub const MAX_ROW_WRITES: usize = 8;
/// Most transactions without an `ok` or `fail` completion in a history
/// given to the oracle.
pub const MAX_UNKNOWN: usize = 6;

/// Whether the oracle can be asked about `h` in bounded time.
///
/// The completion bound does not bound all of the oracle's work: it
/// tries every commit assignment of the unknown transactions (up to
/// 2^30) and grows every ordered selection of a row's unobserved writes,
/// counting only valid chains. A history with one row written 14 times
/// took 266 s at read-uncommitted with a bound of 4,000 completions. So
/// histories with more than [`MAX_ROW_WRITES`] writes to one row or more
/// than [`MAX_UNKNOWN`] unknown transactions are not compared; the
/// checker still runs on them.
pub fn oracle_sized(h: &History) -> bool {
    let mut writes: BTreeMap<(u16, u64), usize> = BTreeMap::new();
    let mut open: BTreeSet<u32> = BTreeSet::new();
    let mut unknown = 0usize;
    for op in &h.ops {
        if op.kind == OpType::Invoke {
            for row in op.txn.iter().filter_map(written_row) {
                *writes.entry(row).or_default() += 1;
            }
            if !open.insert(op.process) {
                unknown += 1;
            }
        } else if open.remove(&op.process) && op.kind == OpType::Info {
            unknown += 1;
        }
    }
    unknown += open.len();
    unknown <= MAX_UNKNOWN && writes.values().all(|&n| n <= MAX_ROW_WRITES)
}

/// The row a write micro-operation writes.
fn written_row(m: &Mop) -> Option<(u16, u64)> {
    match m {
        Mop::Ap { tbl, id, .. }
        | Mop::Mv { tbl, id, .. }
        | Mop::Ins { tbl, id, .. }
        | Mop::Del { tbl, id, .. }
        | Mop::Ups { tbl, id, .. } => Some((*tbl, *id)),
        Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => None,
    }
}

/// What one comparison did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comparison {
    /// Models the checker ruled out.
    pub checker_inconsistent: u32,
    /// Of those, models the oracle also ruled out.
    pub oracle_inconsistent: u32,
    /// Of those, models the oracle could not decide within its limits.
    pub too_large: u32,
    /// Read-uncommitted skipped as the documented oracle limitation.
    pub limitation: u32,
    /// Models not compared because the history is too large for the
    /// oracle to answer in bounded time ([`oracle_sized`]).
    pub not_sized: u32,
    /// The first model the checker ruled out and the oracle found a
    /// consistent completion for: a soundness violation.
    pub violation: Option<String>,
}

/// Run the checker and, for every model it rules out, the oracle.
///
/// The read-uncommitted verdict is not compared on histories of the
/// documented oracle limitation (see [`rolled_back_dirty_write`]).
pub fn compare(h: &History) -> Comparison {
    let opts = CheckOptions {
        models: Vec::new(),
        budget_ms: None,
        step_budget: Some(STEP_BUDGET),
        clock: None,
    };
    let report = check(h, &opts);
    let mut out = Comparison::default();
    let mut ruled_out = Vec::new();
    for mv in &report.models {
        if mv.verdict != Verdict::Inconsistent {
            continue;
        }
        let Some(model) = Model::parse(&mv.model) else {
            continue;
        };
        out.checker_inconsistent += 1;
        ruled_out.push((model, &mv.model));
    }
    if ruled_out.is_empty() {
        return out;
    }
    if !oracle_sized(h) {
        out.not_sized = out.checker_inconsistent;
        return out;
    }
    let share = TOTAL_COMPLETIONS / ruled_out.len() as u64;
    let limits = OracleLimits {
        max_completions: share.max(MIN_PER_MODEL),
        max_txns: MAX_TXNS,
    };
    let limitation =
        ruled_out.iter().any(|(m, _)| *m == Model::ReadUncommitted) && rolled_back_dirty_write(h);
    for (model, name) in ruled_out {
        if model == Model::ReadUncommitted && limitation {
            out.limitation += 1;
            continue;
        }
        match decide_model(h, model, &limits) {
            OracleVerdict::Consistent => {
                out.violation.get_or_insert_with(|| name.clone());
            }
            OracleVerdict::Inconsistent => out.oracle_inconsistent += 1,
            OracleVerdict::TooLarge | OracleVerdict::UnknownModel => out.too_large += 1,
        }
    }
    out
}

/// Whether `h` has the shape of the oracle limitation at read-uncommitted
/// (`docs/theory/SOUNDNESS.md`, "Limitation at read-uncommitted"): a
/// write of a transaction that did not commit was applied, read, and
/// rolled back before another write to the row.
///
/// Detected as: some row has two observed traces (item reads, upsert
/// results, predicate-read rows) that are not prefixes of one another,
/// and one of them holds a token that the other lacks and that was
/// written by a transaction without an `ok` completion (`fail`, `info`
/// or no completion). The oracle keeps one chain per row, so on this
/// shape it can only answer inconsistent.
pub fn rolled_back_dirty_write(h: &History) -> bool {
    let uncommitted = uncommitted_tokens(h);
    if uncommitted.is_empty() {
        return false;
    }
    let mut traces: BTreeMap<(u16, u64), BTreeSet<&[Token]>> = BTreeMap::new();
    for op in h.ops.iter().filter(|o| o.kind == OpType::Ok) {
        for m in &op.txn {
            match m {
                Mop::R {
                    tbl,
                    id,
                    out: Some(t),
                    ..
                }
                | Mop::Ups {
                    tbl,
                    id,
                    out: Some(t),
                    ..
                } => {
                    traces.entry((*tbl, *id)).or_default().insert(t);
                }
                Mop::Pr {
                    tbl,
                    out: Some(rows),
                    ..
                } => {
                    for r in rows {
                        traces.entry((*tbl, r.id)).or_default().insert(&r.trace);
                    }
                }
                _ => {}
            }
        }
    }
    traces.values().any(|set| {
        set.iter().any(|a| {
            set.iter().any(|b| {
                !a.starts_with(b)
                    && !b.starts_with(a)
                    && a.iter().any(|t| uncommitted.contains(t) && !b.contains(t))
            })
        })
    })
}

/// Tokens written by transactions whose invoke has no `ok` completion.
fn uncommitted_tokens(h: &History) -> BTreeSet<Token> {
    let mut open: BTreeMap<u32, Vec<Token>> = BTreeMap::new();
    let mut out = BTreeSet::new();
    for op in &h.ops {
        if op.kind == OpType::Invoke {
            if let Some(prev) = open.insert(op.process, written(op)) {
                out.extend(prev);
            }
            continue;
        }
        let toks = open.remove(&op.process).unwrap_or_default();
        if op.kind != OpType::Ok {
            out.extend(toks);
        }
    }
    out.extend(open.into_values().flatten());
    out
}

fn written(op: &anomaly_history::Op) -> Vec<Token> {
    op.txn.iter().filter_map(Mop::written_token).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::Family;
    use anomaly_oracle_brute::build::{HistoryBuilder, ap, ins, r};

    /// Review case c1b from `SOUNDNESS.md`: T appends 3 and never
    /// completes, R reads [1, 3], U appends 2 and reads [1, 2].
    fn c1b() -> History {
        let mut b = HistoryBuilder::new(Family::D);
        b.txn(0, OpType::Ok, vec![ins(1, 1, 0, 0)]);
        b.invoke(1, 1, &[ap(1, 3)]);
        b.txn(2, OpType::Ok, vec![r(1, &[1, 3])]);
        b.txn(3, OpType::Ok, vec![ap(1, 2), r(1, &[1, 2])]);
        b.build()
    }

    #[test]
    fn detects_the_documented_limitation() {
        assert!(rolled_back_dirty_write(&c1b()));
        // The checker allows c1b at read-uncommitted (G1a only), so the
        // skip is not reached; every model it rules out agrees with the
        // oracle.
        let c = compare(&c1b());
        assert_eq!(c.violation, None);
        assert_eq!(c.limitation, 0);
        assert_eq!(c.oracle_inconsistent, c.checker_inconsistent);
    }

    #[test]
    fn committed_writers_are_not_the_limitation() {
        // Same traces, but T commits: the traces conflict for real.
        let mut b = HistoryBuilder::new(Family::D);
        b.txn(0, OpType::Ok, vec![ins(1, 1, 0, 0)]);
        b.txn(1, OpType::Ok, vec![ap(1, 3)]);
        b.txn(2, OpType::Ok, vec![r(1, &[1, 3])]);
        b.txn(3, OpType::Ok, vec![ap(1, 2), r(1, &[1, 2])]);
        assert!(!rolled_back_dirty_write(&b.build()));
        // Prefix-compatible traces are not the shape either.
        let mut b = HistoryBuilder::new(Family::D);
        b.txn(0, OpType::Ok, vec![ins(1, 1, 0, 0)]);
        b.invoke(1, 1, &[ap(1, 3)]);
        b.txn(2, OpType::Ok, vec![r(1, &[1, 3])]);
        b.txn(3, OpType::Ok, vec![r(1, &[1])]);
        assert!(!rolled_back_dirty_write(&b.build()));
    }

    #[test]
    fn a_lost_update_is_compared_without_violation() {
        let mut b = HistoryBuilder::new(Family::D);
        b.txn(0, OpType::Ok, vec![ins(1, 1, 0, 0)]);
        b.concurrent(
            1,
            vec![
                (OpType::Ok, vec![r(1, &[1]), ap(1, 2)]),
                (OpType::Ok, vec![r(1, &[1]), ap(1, 3)]),
            ],
        );
        b.txn(3, OpType::Ok, vec![r(1, &[1, 2, 3])]);
        let c = compare(&b.build());
        assert_eq!(c.violation, None);
        assert!(c.checker_inconsistent > 0);
        assert_eq!(c.oracle_inconsistent, c.checker_inconsistent);
    }

    #[test]
    fn the_slow_oracle_history_is_not_sized() {
        // 266 s in the oracle at read-uncommitted with 4,000 completions.
        let text = include_str!("../regressions/oracle-slow-read-uncommitted.jsonl");
        let h = anomaly_history::io::read_history(text, &anomaly_history::io::Limits::default())
            .unwrap();
        assert!(!oracle_sized(&h));
        let c = compare(&h);
        assert_eq!(c.not_sized, c.checker_inconsistent);
        assert_eq!(c.violation, None);
    }
}
