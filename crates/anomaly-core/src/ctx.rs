//! Shared state of one check.

use crate::edges::{Edges, Label, Why};
use crate::findings::Findings;
use crate::store::{NONE, Store, WKind};
use crate::txn::{Status, Txn};
use anomaly_history::{EdgeSource, Op, Pred};

/// Everything the inference stages read and write.
#[derive(Debug)]
pub(crate) struct Ctx<'h> {
    pub(crate) ops: &'h [Op],
    pub(crate) txns: Vec<Txn>,
    pub(crate) s: Store,
    pub(crate) e: Edges,
    pub(crate) f: Findings,
}

/// The writer of a successor version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Succ {
    pub(crate) txn: u32,
    /// Write index when the successor is an unobserved write, else `NONE`.
    pub(crate) tail: u32,
}

impl Ctx<'_> {
    pub(crate) fn included(&self, t: u32) -> bool {
        self.txns.get(t as usize).is_some_and(|t| t.included)
    }

    pub(crate) fn failed(&self, t: u32) -> bool {
        self.txns
            .get(t as usize)
            .is_some_and(|t| t.status == Status::Fail)
    }

    pub(crate) fn cite(&self, t: u32) -> u64 {
        self.txns.get(t as usize).map_or(0, |x| x.cite(self.ops))
    }

    /// Included writer transaction of version `k` (1-based) of `row`.
    pub(crate) fn writer_txn(&self, row: u32, k: usize) -> Option<u32> {
        let w = self.s.version_writer(row, k)?;
        self.included(w.txn).then_some(w.txn)
    }

    /// Whether chain position `k` (1-based) is an installed version: its
    /// writer's final write to the row by an included transaction, or a
    /// token no operation in the history wrote. Intermediate and aborted
    /// writes are not versions in Adya's order (ADR 0010).
    pub(crate) fn installed(&self, row: u32, k: usize) -> bool {
        match self.s.version_writer(row, k) {
            None => true,
            Some(w) => w.is_final && self.included(w.txn),
        }
    }

    /// Writers of the next installed version after version `k` of `row`.
    /// Inside the chain this is exact. After the last observed version it
    /// is every unobserved final write that certainly took effect: each one
    /// follows version `k`, so an edge to it stands for one dependency
    /// followed by `ww` edges.
    pub(crate) fn successors(&self, row: u32, k: usize) -> Vec<Succ> {
        let Some(r) = self.s.rows.get(row as usize) else {
            return Vec::new();
        };
        let n = r.chain.len();
        if let Some(j) = (k + 1..=n).find(|&j| self.installed(row, j)) {
            return self
                .writer_txn(row, j)
                .map(|txn| Succ { txn, tail: NONE })
                .into_iter()
                .collect();
        }
        r.tail
            .iter()
            .filter_map(|&w| {
                let wr = self.s.writes.get(w as usize)?;
                let sure = self.included(wr.txn)
                    && wr.is_final
                    && (wr.effective || matches!(wr.kind, WKind::Ins | WKind::Ups));
                sure.then_some(Succ {
                    txn: wr.txn,
                    tail: w,
                })
            })
            .collect()
    }

    /// Add an edge with the common fields filled in.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn edge(
        &mut self,
        from: u32,
        to: u32,
        label: Label,
        source: EdgeSource,
        rule: anomaly_history::RuleId,
        row: u32,
        observed: u32,
        extra: (Option<Pred>, Option<(u32, u32)>, u32),
    ) {
        if from == to || !self.included(from) || !self.included(to) {
            return;
        }
        let mut why = Why::new(rule, row, [self.cite(from), self.cite(to)]);
        why.observed = observed;
        why.pred = extra.0;
        why.cand = extra.1;
        why.tail = extra.2;
        self.e.add(from, to, label, source, why);
    }
}
