//! Register projection: transactions of reads and writes of single values.
//!
//! Each invocation is paired with the next completion of the same process;
//! an invocation without one is [`RegOutcome::Unknown`]. Micro-operations
//! come from the completion when there is one (it carries results), else
//! from the invocation:
//!
//! - every token write (`ins`, `ap`, `mv`, `del`, `ups`) becomes
//!   `Write { key: id, value: tok }`; the read implied by `ups` is not
//!   emitted;
//! - `r` with a known trace becomes `Read { value: last token }`, `None`
//!   (the initial value) for `[]`; unknown results are dropped, and so is
//!   `[]` on a deleted row (see the module docs of `project`);
//! - each row a `pr` returned becomes a read of its last token;
//! - `agg` is dropped.
//!
//! Transactions are listed in invocation order.

use super::{ProjectError, check_keys, deleted_rows};
use crate::io::History;
use crate::op::{Mop, OpType, Trace};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Outcome of a register transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegOutcome {
    /// Completed with `ok`.
    Committed,
    /// Completed with `fail`.
    Aborted,
    /// Completed with `info`, or never completed.
    Unknown,
}

/// A register operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegOp {
    /// Write `value` to `key`.
    Write {
        /// Key (row id).
        key: u64,
        /// Value written (the token).
        value: u64,
    },
    /// Read `key`; `None` is the initial value.
    Read {
        /// Key (row id).
        key: u64,
        /// Value read.
        value: Option<u64>,
    },
}

/// One transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegTxn {
    /// Client process.
    pub process: u32,
    /// Session.
    pub session: u32,
    /// Outcome.
    pub committed: RegOutcome,
    /// Invocation time.
    pub invoke: u64,
    /// Completion time, if completed.
    pub complete: Option<u64>,
    /// Operations in program order.
    pub ops: Vec<RegOp>,
}

/// A register history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RegisterHistory {
    /// Transactions in invocation order.
    pub txns: Vec<RegTxn>,
}

/// Projects `h` onto read/write registers.
pub fn register_projection(h: &History) -> Result<RegisterHistory, ProjectError> {
    check_keys(h)?;
    let deleted = deleted_rows(h);
    let mut txns: Vec<RegTxn> = Vec::new();
    let mut pending: BTreeMap<u32, usize> = BTreeMap::new();
    for op in &h.ops {
        let ops = reg_ops(&op.txn, &deleted);
        if op.kind == OpType::Invoke {
            pending.insert(op.process, txns.len());
            txns.push(RegTxn {
                process: op.process,
                session: op.session,
                committed: RegOutcome::Unknown,
                invoke: op.time,
                complete: None,
                ops,
            });
            continue;
        }
        let txn = pending
            .remove(&op.process)
            .and_then(|i| txns.get_mut(i))
            .ok_or(ProjectError::UnmatchedCompletion { index: op.index })?;
        txn.committed = match op.kind {
            OpType::Ok => RegOutcome::Committed,
            OpType::Fail => RegOutcome::Aborted,
            OpType::Info | OpType::Invoke => RegOutcome::Unknown,
        };
        txn.complete = Some(op.time);
        txn.ops = ops;
    }
    Ok(RegisterHistory { txns })
}

fn reg_ops(txn: &[Mop], deleted: &BTreeSet<(u16, u64)>) -> Vec<RegOp> {
    let mut out = Vec::new();
    let read = |out: &mut Vec<RegOp>, tbl: u16, key: u64, t: &Trace| {
        if !(t.is_empty() && deleted.contains(&(tbl, key))) {
            out.push(RegOp::Read {
                key,
                value: t.last().copied(),
            });
        }
    };
    for m in txn {
        match m {
            Mop::Ap { id, tok, .. }
            | Mop::Ins { id, tok, .. }
            | Mop::Mv { id, tok, .. }
            | Mop::Del { id, tok, .. }
            | Mop::Ups { id, tok, .. } => out.push(RegOp::Write {
                key: *id,
                value: *tok,
            }),
            Mop::R {
                tbl,
                id,
                out: Some(t),
                ..
            } => read(&mut out, *tbl, *id, t),
            Mop::Pr {
                tbl,
                out: Some(rows),
                ..
            } => {
                for row in rows {
                    read(&mut out, *tbl, row.id, &row.trace);
                }
            }
            Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => {}
        }
    }
    out
}

/// Writes one transaction per line in this crate's own plain format (not
/// the input format of any external tool):
///
/// ```text
/// p<process> s<session> <committed|aborted|unknown> i<invoke> c<complete|-> op op ...
/// ```
///
/// where each `op` is `w(key,value)`, `r(key,value)` or `r(key,init)`.
pub fn write_register_text(h: &RegisterHistory) -> String {
    let mut s = String::new();
    for t in &h.txns {
        let outcome = match t.committed {
            RegOutcome::Committed => "committed",
            RegOutcome::Aborted => "aborted",
            RegOutcome::Unknown => "unknown",
        };
        // Writing to a String cannot fail.
        let _ = write!(s, "p{} s{} {outcome} i{} c", t.process, t.session, t.invoke);
        match t.complete {
            Some(c) => {
                let _ = write!(s, "{c}");
            }
            None => s.push('-'),
        }
        for op in &t.ops {
            let _ = match op {
                RegOp::Write { key, value } => write!(s, " w({key},{value})"),
                RegOp::Read {
                    key,
                    value: Some(v),
                } => write!(s, " r({key},{v})"),
                RegOp::Read { key, value: None } => write!(s, " r({key},init)"),
            };
        }
        s.push('\n');
    }
    s
}
