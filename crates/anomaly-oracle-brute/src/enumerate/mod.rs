//! Bounded exhaustive enumeration of synthetic histories, independent of
//! the reference engine.
//!
//! A history is a skeleton plus results. The skeleton is an optional setup
//! transaction (process 0, `ok`, inserting every row with `attrs[0]`),
//! followed by `txns` transactions, each a sequence of 1 to `max_mops`
//! letters from the alphabet the bounds allow, each with an outcome, laid
//! out either all concurrent or one after another. Results are then drawn,
//! for every read of every `ok` transaction, from a finite domain: item
//! reads and upserts return any duplicate-free sequence of the row's
//! non-delete tokens that starts with an inserting token (or `[]` for item
//! reads), up to `max_trace` long; predicate reads return, per row, nothing
//! or one such trace with any `attr` in `attrs`; `COUNT` returns 0 to
//! `rows`; `SUM` returns the sum of any subset of row weights (`wbit` is
//! the row id). `fail` and `info` transactions record no results.
//!
//! In the concurrent layout transactions are interchangeable, so only
//! skeletons whose (shape, outcome) indices are non-decreasing are listed.

mod results;

use anomaly_history::io::History;
use anomaly_history::{Mop, OpType, Pred};

/// A micro-operation kind the bounds may allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    /// Item read.
    R,
    /// Append.
    Ap,
    /// Move (`attr` from `Bounds::attrs`).
    Mv,
    /// Insert.
    Ins,
    /// Delete.
    Del,
    /// Upsert.
    Ups,
    /// Predicate read (one per `Bounds::preds`).
    Pr,
    /// `COUNT(*)` aggregate.
    Count,
    /// `SUM(w)` aggregate.
    Sum,
}

/// Bounds of the enumeration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bounds {
    /// Transactions after the setup transaction.
    pub txns: usize,
    /// Row ids `1..=rows` on table 0.
    pub rows: u64,
    /// Micro-operations per transaction, at most.
    pub max_mops: usize,
    /// `attr` values for writes and returned rows.
    pub attrs: Vec<i64>,
    /// Predicates for predicate reads and aggregates.
    pub preds: Vec<Pred>,
    /// Allowed micro-operation kinds.
    pub ops: Vec<OpKind>,
    /// Outcomes; `OpType::Invoke` means no completion.
    pub outcomes: Vec<OpType>,
    /// Start with an `ok` setup transaction inserting every row.
    pub setup: bool,
    /// Also lay transactions out one after another (else concurrent only).
    pub serial: bool,
    /// Longest trace in a result domain.
    pub max_trace: usize,
}

impl Bounds {
    /// Two transactions, one row, up to two micro-operations each, setup.
    pub fn tiny() -> Bounds {
        Bounds {
            txns: 2,
            rows: 1,
            max_mops: 2,
            attrs: vec![0, 1],
            preds: vec![crate::build::ge(1)],
            ops: vec![OpKind::R, OpKind::Ap, OpKind::Mv, OpKind::Del, OpKind::Pr],
            outcomes: vec![OpType::Ok],
            setup: true,
            serial: false,
            max_trace: 3,
        }
    }

    /// Two transactions over two rows, items and predicates, `info` outcomes.
    /// The predicate names group 0, which holds every row, so a predicate
    /// read and a `COUNT` of it read the same predicate (format 2).
    pub fn small() -> Bounds {
        Bounds {
            txns: 2,
            rows: 2,
            max_mops: 2,
            attrs: vec![0, 1],
            preds: vec![Pred {
                grp: Some(0),
                ..crate::build::ge(1)
            }],
            ops: vec![
                OpKind::R,
                OpKind::Mv,
                OpKind::Ins,
                OpKind::Pr,
                OpKind::Count,
            ],
            outcomes: vec![OpType::Ok, OpType::Info],
            setup: false,
            serial: true,
            max_trace: 2,
        }
    }
}

impl Bounds {
    /// Deletes, moves and `attr <= 0` predicate reads over two rows, with
    /// `ok`, `info` and `fail` outcomes, one micro-operation each. Covers
    /// the H4 info-delete counterexample of `SOUNDNESS.md`.
    pub fn deletes() -> Bounds {
        Bounds {
            txns: 2,
            rows: 2,
            max_mops: 1,
            attrs: vec![0, 1],
            preds: vec![crate::build::le(0)],
            ops: vec![OpKind::R, OpKind::Del, OpKind::Mv, OpKind::Pr],
            outcomes: vec![OpType::Ok, OpType::Info, OpType::Fail],
            setup: true,
            serial: true,
            max_trace: 2,
        }
    }

    /// Three transactions of up to two micro-operations on one row: reads,
    /// appends, moves and `attr >= 1` predicate reads, all `ok`.
    pub fn wide() -> Bounds {
        Bounds {
            txns: 3,
            rows: 1,
            max_mops: 2,
            attrs: vec![0, 1],
            preds: vec![crate::build::ge(1)],
            ops: vec![OpKind::R, OpKind::Ap, OpKind::Mv, OpKind::Pr],
            outcomes: vec![OpType::Ok],
            setup: true,
            serial: false,
            max_trace: 2,
        }
    }

    /// Look up a preset by name: `tiny`, `small`, `deletes` or `wide`.
    pub fn preset(name: &str) -> Option<Bounds> {
        match name {
            "tiny" => Some(Bounds::tiny()),
            "small" => Some(Bounds::small()),
            "deletes" => Some(Bounds::deletes()),
            "wide" => Some(Bounds::wide()),
            _ => None,
        }
    }
}

/// One letter of a transaction's shape: a micro-operation kind with its
/// row (writes and item reads), `attr` (moves, inserts, upserts) or
/// predicate index (predicate reads and aggregates).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Letter {
    pub kind: OpKind,
    pub row: u64,
    pub attr: i64,
    pub pred: usize,
}

fn letter(kind: OpKind, row: u64, attr: i64, pred: usize) -> Letter {
    Letter {
        kind,
        row,
        attr,
        pred,
    }
}

/// The alphabet: (kind, row, attr, predicate index) tuples.
fn alphabet(b: &Bounds) -> Vec<Letter> {
    let mut out = Vec::new();
    for &k in &b.ops {
        match k {
            OpKind::R | OpKind::Ap | OpKind::Del => {
                out.extend((1..=b.rows).map(|r| letter(k, r, 0, 0)));
            }
            OpKind::Mv | OpKind::Ins | OpKind::Ups => {
                for r in 1..=b.rows {
                    out.extend(b.attrs.iter().map(|&a| letter(k, r, a, 0)));
                }
            }
            OpKind::Pr | OpKind::Count | OpKind::Sum => {
                out.extend((0..b.preds.len()).map(|p| letter(k, 0, 0, p)));
            }
        }
    }
    out
}

/// Every sequence of 1 to `max` letters, shortest first.
fn shapes(alpha: &[Letter], max: usize) -> Vec<Vec<Letter>> {
    let mut out: Vec<Vec<Letter>> = Vec::new();
    let mut layer: Vec<Vec<Letter>> = vec![Vec::new()];
    for _ in 0..max {
        let mut next = Vec::new();
        for s in &layer {
            for &l in alpha {
                let mut t = s.clone();
                t.push(l);
                next.push(t);
            }
        }
        out.extend(next.iter().cloned());
        layer = next;
    }
    out
}

/// Iterator over every history within the bounds.
#[derive(Debug, Clone)]
pub struct Enumerator {
    b: Bounds,
    shapes: Vec<Vec<Letter>>,
    /// Skeleton digits: per transaction an index into shapes x outcomes.
    skel: Vec<usize>,
    serial: bool,
    /// Completed micro-operations of the current skeleton, per transaction,
    /// as result domains (one element for writes).
    domains: Vec<Vec<Vec<Mop>>>,
    plan: Vec<OpType>,
    res: Vec<usize>,
    done: bool,
}

impl Enumerator {
    /// Start an enumeration.
    pub fn new(b: Bounds) -> Enumerator {
        let shapes = shapes(&alphabet(&b), b.max_mops);
        let empty = shapes.is_empty() || b.outcomes.is_empty() || b.txns == 0;
        let mut e = Enumerator {
            skel: vec![0; b.txns],
            serial: false,
            shapes,
            domains: Vec::new(),
            plan: Vec::new(),
            res: Vec::new(),
            done: empty,
            b,
        };
        if !e.done {
            e.load_skeleton();
        }
        e
    }

    fn radix(&self) -> usize {
        self.shapes.len() * self.b.outcomes.len()
    }

    /// Advance the skeleton to the next canonical one; false when done.
    fn next_skeleton(&mut self) -> bool {
        let radix = self.radix();
        loop {
            let mut carried = true;
            for d in &mut self.skel {
                *d += 1;
                if *d < radix {
                    carried = false;
                    break;
                }
                *d = 0;
            }
            if carried {
                if self.serial || !self.b.serial {
                    return false;
                }
                self.serial = true;
            }
            // Concurrent layout: interchangeable transactions, list each
            // multiset once (digits non-increasing from the last).
            if self.serial || self.skel.windows(2).all(|w| w[0] <= w[1]) {
                return true;
            }
        }
    }

    fn load_skeleton(&mut self) {
        let nout = self.b.outcomes.len();
        let plan: Vec<(OpType, Vec<Letter>)> = self
            .skel
            .iter()
            .map(|&d| (self.b.outcomes[d % nout], self.shapes[d / nout].clone()))
            .collect();
        let (domains, kinds) = results::domains(&self.b, &plan);
        self.domains = domains;
        self.plan = kinds;
        self.res = vec![0; self.domains.iter().map(Vec::len).sum()];
    }

    fn build(&self) -> History {
        let mut picks = self.res.iter();
        let txns: Vec<Vec<Mop>> = self
            .domains
            .iter()
            .map(|t| {
                t.iter()
                    .map(|d| d[*picks.next().unwrap_or(&0)].clone())
                    .collect()
            })
            .collect();
        results::lay_out(&self.b, self.serial, &self.plan, txns)
    }

    fn next_result(&mut self) -> bool {
        let flat: Vec<usize> = self.domains.iter().flatten().map(Vec::len).collect();
        for (i, n) in self.res.iter_mut().zip(flat) {
            *i += 1;
            if *i < n {
                return true;
            }
            *i = 0;
        }
        false
    }
}

impl Iterator for Enumerator {
    type Item = History;

    fn next(&mut self) -> Option<History> {
        if self.done {
            return None;
        }
        let h = self.build();
        if !self.next_result() {
            if self.next_skeleton() {
                self.load_skeleton();
            } else {
                self.done = true;
            }
        }
        Some(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{del, le, pr};

    fn micro(serial: bool) -> Bounds {
        Bounds {
            txns: 1,
            rows: 1,
            max_mops: 1,
            attrs: vec![0],
            preds: vec![],
            ops: vec![OpKind::R],
            outcomes: vec![OpType::Ok],
            setup: true,
            serial,
            max_trace: 2,
        }
    }

    #[test]
    fn micro_counts() {
        // One read of row 1 after the setup insert: result [] or [1].
        assert_eq!(Enumerator::new(micro(false)).count(), 2);
        // The serial layout lists the same two again.
        assert_eq!(Enumerator::new(micro(true)).count(), 4);
        let mut empty = micro(false);
        empty.ops.clear();
        assert_eq!(Enumerator::new(empty).count(), 0);
        assert!(Bounds::preset("nope").is_none());
    }

    #[test]
    fn concurrent_layout_lists_multisets_once() {
        let mut b = micro(false);
        b.txns = 2;
        b.ops = vec![OpKind::Ap, OpKind::Del];
        b.outcomes = vec![OpType::Ok, OpType::Info];
        // Two letters x two outcomes = 4 kinds; multisets of 2: 10.
        assert_eq!(Enumerator::new(b).count(), 10);
    }

    #[test]
    fn deterministic_and_contains_the_info_delete_counterexample() {
        let a: Vec<_> = Enumerator::new(Bounds::deletes()).take(500).collect();
        let b: Vec<_> = Enumerator::new(Bounds::deletes()).take(500).collect();
        assert_eq!(a, b);
        let target = |h: &anomaly_history::io::History| {
            let txns: Vec<_> = h.ops.iter().filter(|o| o.kind != OpType::Invoke).collect();
            txns.len() == 3
                && txns[1].kind == OpType::Info
                && txns[1].txn == vec![del(1, 3)]
                && txns[2].kind == OpType::Ok
                && txns[2].txn == vec![pr(le(0), &[(2, &[2], 0)])]
        };
        assert!(Enumerator::new(Bounds::deletes()).any(|h| target(&h)));
    }
}
