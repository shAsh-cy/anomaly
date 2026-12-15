//! The syntactic exhaustive set: every well-formed history within small
//! bounds, not only executions of some engine, up to renaming of rows,
//! transactions, processes, sessions and tokens.
//!
//! A history is a skeleton (per transaction an outcome and a sequence of
//! micro-operations; a real-time, process and session layout) plus the
//! results of the reads of its `ok` transactions. Skeletons are listed
//! once per orbit under renaming: transactions are permuted and the two
//! row labels swapped, and only the least form is kept (`canonical`).
//! Results range over everything a read could return that some
//! completion can explain under some model (`domain.rs`); a result no
//! completion explains makes the history inconsistent with every model,
//! so leaving it out cannot hide a soundness violation. The test
//! `excluded_results_are_inconsistent_everywhere` checks that claim with
//! the oracle on a bound where the full result space is small.
//!
//! The `lock` flag of `r` and `pr` (`FOR UPDATE`) is not varied: neither
//! the checker nor the oracle reads it (SPEC H7).

mod canon;
mod domain;
mod gate;
mod layout;
mod sample;
mod skeleton;

pub use canon::signature;
pub use gate::{SyntaxStats, syntax_gate};
pub use sample::from_bytes;
pub use skeleton::Skeletons;

use crate::enumerate::OpKind;
use anomaly_history::io::History;
use anomaly_history::{OpType, Pred};

/// Call `f` with every history of the set, in a fixed order.
pub fn for_each_history(b: &SyntaxBounds, f: &mut dyn FnMut(&History)) {
    let sk = Skeletons::new(b.clone());
    sk.for_each(&mut |plan| domain::for_each_history(b, plan, f));
}

/// (canonical skeletons, histories) of the set, counted without building
/// the histories.
pub fn count(b: &SyntaxBounds) -> (u64, u64) {
    let sk = Skeletons::new(b.clone());
    let (mut skel, mut hist) = (0u64, 0u64);
    sk.for_each(&mut |plan| {
        skel += 1;
        let n: u64 = domain::domains(b, plan)
            .iter()
            .flatten()
            .map(|d| d.len() as u64)
            .product();
        hist += n;
    });
    (skel, hist)
}

/// Which real-time, process and session layouts are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Orders {
    /// All transactions overlap: no order edge.
    Concurrent,
    /// Every real-time order of invocations and completions, each
    /// transaction on its own process and session.
    RealTime,
    /// As `RealTime`, plus every way to share processes and sessions.
    Sessions,
}

/// Bounds of the syntactic set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxBounds {
    /// Transactions.
    pub txns: usize,
    /// Micro-operations per transaction, at most.
    pub max_mops: usize,
    /// Micro-operations over all transactions, at most.
    pub max_total: usize,
    /// Row ids `1..=rows` on table 0, each in group 0 with `wbit = id`.
    pub rows: u64,
    /// `attr` values for writes.
    pub attrs: Vec<i64>,
    /// Predicates for predicate reads and aggregates (aggregates get
    /// `grp = 0`).
    pub preds: Vec<Pred>,
    /// Micro-operation kinds.
    pub ops: Vec<OpKind>,
    /// Outcomes; `OpType::Invoke` means no completion.
    pub outcomes: Vec<OpType>,
    /// Layouts.
    pub orders: Orders,
    /// Longest trace in a result.
    pub max_trace: usize,
    /// List reads in transactions that are not `ok`. Their result is
    /// unknown, so they constrain nothing; listing them tests only that
    /// the checker ignores them.
    pub inert_reads: bool,
    /// Results over the full space (any duplicate-free token sequence of
    /// the row, any `attr`, any `COUNT` and `SUM` within the rows), not
    /// only what some completion explains. For the test of the claim
    /// above.
    pub full_results: bool,
}

/// Every micro-operation kind.
pub const ALL_OPS: [OpKind; 9] = [
    OpKind::R,
    OpKind::Ap,
    OpKind::Mv,
    OpKind::Ins,
    OpKind::Del,
    OpKind::Ups,
    OpKind::Pr,
    OpKind::Count,
    OpKind::Sum,
];

/// Every outcome: `ok`, `fail`, `info` and no completion.
pub const ALL_OUTCOMES: [OpType; 4] = [OpType::Ok, OpType::Fail, OpType::Info, OpType::Invoke];

impl SyntaxBounds {
    fn base(txns: usize, max_mops: usize, max_total: usize) -> SyntaxBounds {
        SyntaxBounds {
            txns,
            max_mops,
            max_total,
            rows: 2,
            attrs: vec![0, 1],
            preds: vec![crate::build::ge(1)],
            ops: ALL_OPS.to_vec(),
            outcomes: ALL_OUTCOMES.to_vec(),
            orders: Orders::RealTime,
            max_trace: 3,
            inert_reads: false,
            full_results: false,
        }
    }

    /// Named bounds: `syn2x2` (two transactions of up to two
    /// micro-operations), `syn2x3t4` (two of up to three, four in all),
    /// `syn3x1` (three of one), `syn3x2t4` (three of up to two, four in
    /// all), and `micro` (for tests).
    pub fn preset(name: &str) -> Option<SyntaxBounds> {
        Some(match name {
            "micro" => SyntaxBounds {
                rows: 1,
                ops: vec![OpKind::R, OpKind::Ap, OpKind::Ups, OpKind::Pr],
                orders: Orders::Concurrent,
                ..SyntaxBounds::base(2, 1, 2)
            },
            "syn2x2" => SyntaxBounds::base(2, 2, 4),
            "syn2x2s" => SyntaxBounds {
                orders: Orders::Sessions,
                ..SyntaxBounds::base(2, 2, 4)
            },
            "syn3x1s" => SyntaxBounds {
                orders: Orders::Sessions,
                ..SyntaxBounds::base(3, 1, 3)
            },
            "syn2x3t4s" => SyntaxBounds {
                orders: Orders::Sessions,
                ..SyntaxBounds::base(2, 3, 4)
            },
            "syn2x3t4" => SyntaxBounds::base(2, 3, 4),
            "syn2x3t5" => SyntaxBounds::base(2, 3, 5),
            "syn3x1" => SyntaxBounds::base(3, 1, 3),
            "syn3x2t4" => SyntaxBounds::base(3, 2, 4),
            "syn3x2t5" => SyntaxBounds::base(3, 2, 5),
            "syn2x3" => SyntaxBounds::base(2, 3, 6),
            "syn3x2" => SyntaxBounds::base(3, 2, 6),
            _ => return None,
        })
    }
}

impl Orders {
    /// Name used in reports.
    pub fn name(self) -> &'static str {
        match self {
            Orders::Concurrent => "concurrent",
            Orders::RealTime => "real-time",
            Orders::Sessions => "sessions",
        }
    }
}

#[cfg(test)]
mod tests;
