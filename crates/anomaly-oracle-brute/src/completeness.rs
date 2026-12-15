//! Completeness breakdown: for a history the oracle rules out at a model
//! and a checker does not, the class of the oracle's witness and a cause
//! from a fixed list (`docs/theory/COMPLETENESS.md`).
//!
//! Witness class. The oracle has no single witness cycle: it rules a model
//! out when no completion passes. The class reported is a documented
//! choice: the phenomenon proscribed by the weakest model the oracle rules
//! out, in `Model::ALL` order, or `no-completion` when no completion
//! explains the recorded results under any model's read rules
//! ([`crate::explainable`]).
//!
//! Cause, first that applies, in this order:
//!
//! 1. `unrealisable`: no completion explains the results (the witness is
//!    `no-completion`). The checker's definite-bug rules do not cover
//!    every such history.
//! 2. `info-transaction`: the history has transactions with an `info` or
//!    no completion (at most [`MAX_UNKNOWN`]), and the checker rules the
//!    model out in every resolution of them into `ok` or `fail`. The miss
//!    comes from not knowing their outcome.
//! 3. `strict-internal`: the model is above read-uncommitted and a
//!    committed transaction reads a row after its own writes and sees
//!    another transaction's token after its first own token, or a
//!    returned `attr` other than its own: the rule ADR 0012 relaxed
//!    would have reported it.
//! 4. `h4-range`: a write nobody observed, of a transaction that did not
//!    fail, lands on a table some committed predicate read or aggregate
//!    reads. H4 bounds such a write's position by a range, which loses
//!    anti-dependencies.
//! 5. `unobserved-write`: a write nobody observed (position unknown) on a
//!    table no predicate read reads.
//! 6. `other`.
//!
//! The order puts the counterfactual tests first; the last three are
//! shapes of the history, so a cause is a description of where the miss
//! sits, not a proof that removing that feature would recover it.

use crate::{Model, OracleVerdict};
use anomaly_history::io::History;
use anomaly_history::{Mop, Op, OpType, Token};
use std::collections::{BTreeMap, BTreeSet};

/// Most transactions of unknown outcome resolved in the `info-transaction`
/// test (2^n checker runs).
pub const MAX_UNKNOWN: usize = 4;

/// The class of the oracle's witness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Witness {
    /// No completion explains the recorded results.
    NoCompletion,
    /// Ruled out at read-uncommitted: write cycle.
    G0,
    /// Ruled out from read-committed: aborted, intermediate or circular
    /// information flow.
    G1,
    /// Ruled out from repeatable-read: item anti-dependency cycle.
    G2Item,
    /// Ruled out from snapshot isolation: a cycle with non-adjacent
    /// anti-dependencies, or a snapshot-read violation.
    GSi,
    /// Ruled out from serializable: any anti-dependency cycle.
    G2,
    /// Ruled out only with session order.
    GSession,
    /// Ruled out only with real-time order.
    GRealtime,
}

impl Witness {
    /// Every class, weakest model first.
    pub const ALL: [Witness; 8] = [
        Witness::NoCompletion,
        Witness::G0,
        Witness::G1,
        Witness::G2Item,
        Witness::GSi,
        Witness::G2,
        Witness::GSession,
        Witness::GRealtime,
    ];

    /// Name used in reports.
    pub fn name(self) -> &'static str {
        match self {
            Witness::NoCompletion => "no-completion",
            Witness::G0 => "G0",
            Witness::G1 => "G1",
            Witness::G2Item => "G2-item",
            Witness::GSi => "G-SI",
            Witness::G2 => "G2",
            Witness::GSession => "G-session",
            Witness::GRealtime => "G-realtime",
        }
    }

    /// The class from the oracle's verdicts at every model (in
    /// `Model::ALL` order) and its answer to [`crate::explainable`].
    /// `None` when the oracle rules out no model.
    pub fn of(verdicts: &[OracleVerdict], explain: OracleVerdict) -> Option<Witness> {
        if explain == OracleVerdict::Inconsistent {
            return Some(Witness::NoCompletion);
        }
        let first = verdicts
            .iter()
            .position(|v| *v == OracleVerdict::Inconsistent)?;
        Some(match Model::ALL.get(first)? {
            Model::ReadUncommitted => Witness::G0,
            Model::ReadCommitted => Witness::G1,
            Model::RepeatableRead => Witness::G2Item,
            Model::SnapshotIsolation => Witness::GSi,
            Model::Serializable => Witness::G2,
            Model::StrongSessionSnapshotIsolation | Model::StrongSessionSerializable => {
                Witness::GSession
            }
            Model::StrictSerializable => Witness::GRealtime,
        })
    }
}

/// Why the checker missed an inconsistency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    /// No completion explains the results.
    Unrealisable,
    /// Outcome of an `info` or unfinished transaction unknown.
    InfoTransaction,
    /// The strict internal rule relaxed by ADR 0012.
    StrictInternal,
    /// H4's bounded range for an unobserved write under a predicate read.
    H4Range,
    /// Position of an unobserved write unknown.
    UnobservedWrite,
    /// None of the above.
    Other,
}

impl Cause {
    /// Every cause, in test order.
    pub const ALL: [Cause; 6] = [
        Cause::Unrealisable,
        Cause::InfoTransaction,
        Cause::StrictInternal,
        Cause::H4Range,
        Cause::UnobservedWrite,
        Cause::Other,
    ];

    /// Name used in reports.
    pub fn name(self) -> &'static str {
        match self {
            Cause::Unrealisable => "unrealisable",
            Cause::InfoTransaction => "info-transaction",
            Cause::StrictInternal => "strict-internal",
            Cause::H4Range => "h4-range",
            Cause::UnobservedWrite => "unobserved-write",
            Cause::Other => "other",
        }
    }
}

/// A checker as the soundness harness takes it: per model name, whether
/// it rules the model out.
pub type Checker<'a> = &'a (dyn Fn(&History) -> Vec<(String, bool)> + Sync);

/// The cause of a miss at `model` (see the module documentation).
pub fn cause(h: &History, model: Model, witness: Witness, checker: Checker<'_>) -> Cause {
    if witness == Witness::NoCompletion {
        return Cause::Unrealisable;
    }
    if info_resolves(h, model, checker) {
        return Cause::InfoTransaction;
    }
    if model != Model::ReadUncommitted && strict_internal(h) {
        return Cause::StrictInternal;
    }
    let unobserved = unobserved_tables(h);
    if unobserved.is_empty() {
        return Cause::Other;
    }
    let pred_tables = predicate_tables(h);
    if unobserved.iter().any(|t| pred_tables.contains(t)) {
        Cause::H4Range
    } else {
        Cause::UnobservedWrite
    }
}

/// A short shape of `h`: the micro-operation kinds and outcomes it uses.
pub fn shape(h: &History) -> String {
    let mut kinds = BTreeSet::new();
    let mut outcomes = BTreeSet::new();
    for t in txns(h) {
        outcomes.insert(match t.end.map(|e| h.ops[e].kind) {
            Some(OpType::Ok) => "ok",
            Some(OpType::Fail) => "fail",
            Some(OpType::Info) => "info",
            Some(OpType::Invoke) | None => "open",
        });
        for m in &h.ops[t.start].txn {
            kinds.insert(match m {
                Mop::R { .. } => "r",
                Mop::Ap { .. } => "ap",
                Mop::Mv { .. } => "mv",
                Mop::Ins { .. } => "ins",
                Mop::Del { .. } => "del",
                Mop::Ups { .. } => "ups",
                Mop::Pr { .. } => "pr",
                Mop::Agg { .. } => "agg",
            });
        }
    }
    let k: Vec<&str> = kinds.into_iter().collect();
    let o: Vec<&str> = outcomes.into_iter().collect();
    format!("{} | {}", k.join(" "), o.join(" "))
}

/// A transaction: its invoke and completion operations.
#[derive(Debug, Clone, Copy)]
struct Txn {
    start: usize,
    end: Option<usize>,
}

fn txns(h: &History) -> Vec<Txn> {
    let mut open: BTreeMap<u32, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for (i, op) in h.ops.iter().enumerate() {
        if op.kind == OpType::Invoke {
            if let Some(s) = open.insert(op.process, i) {
                out.push(Txn {
                    start: s,
                    end: None,
                });
            }
        } else if let Some(s) = open.remove(&op.process) {
            out.push(Txn {
                start: s,
                end: Some(i),
            });
        }
    }
    out.extend(open.into_values().map(|s| Txn {
        start: s,
        end: None,
    }));
    out.sort_by_key(|t| t.start);
    out
}

fn kind(h: &History, t: Txn) -> OpType {
    t.end.map_or(OpType::Invoke, |e| h.ops[e].kind)
}

/// Whether the checker rules `model` out in every resolution of the
/// unknown transactions into `ok` (results unknown) or `fail`.
fn info_resolves(h: &History, model: Model, checker: Checker<'_>) -> bool {
    let all = txns(h);
    let unknown: Vec<Txn> = all
        .into_iter()
        .filter(|&t| matches!(kind(h, t), OpType::Info | OpType::Invoke))
        .collect();
    if unknown.is_empty() || unknown.len() > MAX_UNKNOWN {
        return false;
    }
    (0u32..(1 << unknown.len())).all(|mask| {
        let r = resolve(h, &unknown, mask);
        checker(&r).iter().any(|(m, bad)| *bad && m == model.name())
    })
}

/// `h` with unknown transaction `i` committed when bit `i` of `mask` is
/// set and failed otherwise. A missing completion is appended at the end.
fn resolve(h: &History, unknown: &[Txn], mask: u32) -> History {
    let mut g = h.clone();
    let mut extra = Vec::new();
    for (bit, t) in unknown.iter().enumerate() {
        let kind = if mask & (1 << bit) != 0 {
            OpType::Ok
        } else {
            OpType::Fail
        };
        if let Some(e) = t.end {
            g.ops[e].kind = kind;
            g.ops[e].error = None;
        } else {
            let start = &h.ops[t.start];
            extra.push(Op {
                kind,
                txn: start.txn.clone(),
                error: None,
                ..start.clone()
            });
        }
    }
    let mut time = g.ops.iter().map(|o| o.time).max().unwrap_or(0);
    for mut op in extra {
        time += 1;
        op.index = g.ops.len() as u64;
        op.time = time;
        g.ops.push(op);
    }
    g
}

/// Tokens some committed result shows.
fn observed(h: &History) -> BTreeSet<Token> {
    let mut seen = BTreeSet::new();
    for op in h.ops.iter().filter(|o| o.kind == OpType::Ok) {
        for m in &op.txn {
            match m {
                Mop::R { out: Some(t), .. } | Mop::Ups { out: Some(t), .. } => {
                    seen.extend(t.iter().copied());
                }
                Mop::Pr {
                    out: Some(rows), ..
                } => {
                    for r in rows {
                        seen.extend(r.trace.iter().copied());
                    }
                }
                _ => {}
            }
        }
    }
    seen
}

/// Tables with a write nobody observed, of a transaction that did not
/// fail.
fn unobserved_tables(h: &History) -> BTreeSet<u16> {
    let seen = observed(h);
    let mut out = BTreeSet::new();
    for t in txns(h) {
        if kind(h, t) == OpType::Fail {
            continue;
        }
        for m in &h.ops[t.start].txn {
            if m.written_token().is_some_and(|tok| !seen.contains(&tok)) {
                out.insert(m.tbl());
            }
        }
    }
    out
}

/// Tables a committed predicate read or aggregate reads.
fn predicate_tables(h: &History) -> BTreeSet<u16> {
    h.ops
        .iter()
        .filter(|o| o.kind == OpType::Ok)
        .flat_map(|o| &o.txn)
        .filter_map(|m| match m {
            Mop::Pr { tbl, .. } | Mop::Agg { tbl, .. } => Some(*tbl),
            _ => None,
        })
        .collect()
}

/// Whether a committed transaction reads a row after its own writes and
/// sees another token after its first own token, or another `attr`.
fn strict_internal(h: &History) -> bool {
    h.ops
        .iter()
        .filter(|o| o.kind == OpType::Ok)
        .any(|o| strict_txn(&o.txn))
}

fn strict_txn(mops: &[Mop]) -> bool {
    // Per (table, id): own tokens in order, and the own `attr` if known.
    let mut own: BTreeMap<(u16, u64), (Vec<Token>, Option<i64>)> = BTreeMap::new();
    let breaks = |own: &[Token], t: &[Token]| {
        !own.is_empty()
            && t.iter()
                .position(|x| *x == own[0])
                .is_some_and(|i| t[i..] != *own)
    };
    for m in mops {
        match m {
            Mop::R {
                tbl,
                id,
                out: Some(t),
                ..
            } => {
                if own.get(&(*tbl, *id)).is_some_and(|(o, _)| breaks(o, t)) {
                    return true;
                }
            }
            Mop::Pr {
                tbl,
                out: Some(rows),
                ..
            } => {
                for r in rows {
                    if let Some((o, a)) = own.get(&(*tbl, r.id))
                        && (breaks(o, &r.trace) || a.is_some_and(|a| a != r.attr))
                    {
                        return true;
                    }
                }
            }
            _ => {}
        }
        let Some(tok) = m.written_token() else {
            continue;
        };
        let (tbl, id) = match m {
            Mop::Ap { tbl, id, .. }
            | Mop::Mv { tbl, id, .. }
            | Mop::Ins { tbl, id, .. }
            | Mop::Del { tbl, id, .. }
            | Mop::Ups { tbl, id, .. } => (*tbl, *id),
            Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => continue,
        };
        let e = own.entry((tbl, id)).or_default();
        e.0.push(tok);
        match m {
            Mop::Mv { attr, .. } | Mop::Ins { attr, .. } => e.1 = Some(*attr),
            Mop::Ups { out: Some(t), .. } if breaks(&e.0, t) => return true,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_shape() {
        let ups = |tok, out: Option<Vec<u64>>| Mop::Ups {
            tbl: 0,
            id: 1,
            tok,
            attr: 0,
            wbit: 1,
            grp: 0,
            out,
        };
        // [2], then [2, 1, 3]: a foreign token between own tokens.
        assert!(strict_txn(&[
            ups(2, Some(vec![2])),
            ups(3, Some(vec![2, 1, 3]))
        ]));
        // [2], then [2, 3]: own tokens only.
        assert!(!strict_txn(&[
            ups(2, Some(vec![2])),
            ups(3, Some(vec![2, 3]))
        ]));
        // A foreign token before the first own token is fine.
        assert!(!strict_txn(&[ups(2, Some(vec![1, 2]))]));
    }

    #[test]
    fn witness_order() {
        use OracleVerdict::{Consistent as C, Inconsistent as I};
        assert_eq!(
            Witness::of(&[C, C, I, I, I, I, I, I], C),
            Some(Witness::G2Item)
        );
        assert_eq!(
            Witness::of(&[C, C, C, C, C, C, C, I], C),
            Some(Witness::GRealtime)
        );
        assert_eq!(Witness::of(&[I; 8], I), Some(Witness::NoCompletion));
        assert_eq!(Witness::of(&[C; 8], C), None);
    }
}
