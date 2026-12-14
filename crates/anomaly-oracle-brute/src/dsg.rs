//! The direct serialization graph (Adya) of one completion.
//!
//! Nodes are transactions (indices into `Facts::txns`); only committed
//! transactions get edges. Definitions, for a row x with installed versions
//! in chain order:
//!
//! - `ww`: Tj installs the next installed version after Ti's.
//! - item `wr`: Tj reads a version Ti wrote.
//! - item `rw`: Ti reads version `x_k` and Tj installs the next installed
//!   version after `x_k` (after `absent`, the first installed version).
//! - predicate `wr` (Adya, "predicate-read-depends"): Tj's version set holds
//!   `x_k`, and Ti installed some `x_i` at or before `x_k` that changes the
//!   matches of Tj's predicate (`x_i` matches and its installed predecessor
//!   does not, or the reverse; `absent` and tombstones never match).
//! - predicate `rw` (Adya, "predicate-anti-depends"): Ti's version set holds
//!   `x_k`, and Tj installed some `x_j` after `x_k` that changes the matches.
//! - order edges: from a transaction that completed `ok` to one invoked
//!   after its completion (process, session) or after its completion time
//!   (realtime).
//!
//! Reads of a transaction's own versions add no edges (own reads are
//! constrained in `sites.rs` instead). A predicate read also reads, as item
//! reads, the rows it returned (the matching versions of its version set).

use crate::sites::{Ctx, Site, SiteKind};
use anomaly_history::Pred;

/// Edge kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ek {
    Ww,
    WrItem,
    WrPred,
    RwItem,
    RwPred,
    Process,
    Session,
    Realtime,
}

/// One directed edge between transactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Edge {
    pub from: usize,
    pub to: usize,
    pub kind: Ek,
}

struct Builder<'a, 'b> {
    ctx: &'a Ctx<'b>,
    edges: Vec<Edge>,
}

impl Builder<'_, '_> {
    fn push(&mut self, from: usize, to: usize, kind: Ek) {
        if from != to && self.ctx.is_committed(from) && self.ctx.is_committed(to) {
            self.edges.push(Edge { from, to, kind });
        }
    }

    fn ww(&mut self) {
        for v in self.ctx.views {
            let mut prev: Option<usize> = None;
            for (p, &inst) in v.installed.iter().enumerate() {
                if !inst {
                    continue;
                }
                let w = v.writer[p];
                if let Some(q) = prev {
                    self.push(q, w, Ek::Ww);
                }
                prev = Some(w);
            }
        }
    }

    /// Item read of version `v` of `row` by `reader`.
    fn item(&mut self, reader: usize, row: usize, v: Option<usize>) {
        self.item_tagged(reader, row, v, Ek::RwItem);
    }

    /// Item read of version `v` of `row`; `rw` is the tag of its
    /// anti-dependency.
    fn item_tagged(&mut self, reader: usize, row: usize, v: Option<usize>, rw: Ek) {
        let Some(view) = self.ctx.views.get(row) else {
            return;
        };
        if let Some(p) = v {
            let w = view.writer[p];
            if w == reader {
                return;
            }
            self.push(w, reader, Ek::WrItem);
        }
        let start = v.map_or(0, |p| p + 1);
        let next = (start..view.chain.len()).find(|&q| view.installed[q]);
        if let Some(q) = next {
            self.push(reader, view.writer[q], rw);
        }
    }

    /// Predicate read of `pred` that chose version `v` of `row`.
    fn pred(&mut self, reader: usize, row: usize, v: Option<usize>, pred: &Pred) {
        let Some(view) = self.ctx.views.get(row) else {
            return;
        };
        if v.is_some_and(|p| view.writer[p] == reader) {
            return;
        }
        let mut prev_matches = false; // `absent` never matches
        for (i, &inst) in view.installed.iter().enumerate() {
            if !inst {
                continue;
            }
            let m = view.matches(Some(i), pred);
            let changes = m != prev_matches;
            prev_matches = m;
            if !changes {
                continue;
            }
            if v.is_some_and(|k| i <= k) {
                self.push(view.writer[i], reader, Ek::WrPred);
            } else {
                self.push(reader, view.writer[i], Ek::RwPred);
            }
        }
    }

    fn site(&mut self, s: &Site, pick: &[Option<usize>]) {
        match &s.kind {
            SiteKind::Item { row, .. } => {
                if let Some(&v) = pick.first() {
                    // ADR 0011: a point read that returned no row (it read
                    // `absent` or a tombstone) is an empty predicate read of
                    // its key, so its anti-dependency is predicate-tagged.
                    let empty = v.is_none_or(|p| {
                        self.ctx
                            .views
                            .get(*row)
                            .is_some_and(|w| w.del.get(p).copied().unwrap_or(false))
                    });
                    let rw = if empty { Ek::RwPred } else { Ek::RwItem };
                    self.item_tagged(s.txn, *row, v, rw);
                }
            }
            SiteKind::Prior { row, .. } | SiteKind::Noop { row } => {
                if let Some(&v) = pick.first() {
                    self.item(s.txn, *row, v);
                }
            }
            SiteKind::Pred { rows, pred, out } => {
                let is_rows = matches!(out, crate::sites::PredOut::Rows(_));
                for (&row, &v) in rows.iter().zip(pick) {
                    self.pred(s.txn, row, v, pred);
                    let returned = self.ctx.views.get(row).is_some_and(|w| w.matches(v, pred));
                    if is_rows && returned {
                        self.item(s.txn, row, v);
                    }
                }
            }
        }
    }

    fn order(&mut self) {
        let txns = &self.ctx.facts.txns;
        for (i, a) in txns.iter().enumerate() {
            if a.status != crate::view::Status::Ok {
                continue;
            }
            for (j, b) in txns.iter().enumerate() {
                if a.complete_index < b.invoke_index {
                    if a.process == b.process {
                        self.push(i, j, Ek::Process);
                    }
                    if a.session == b.session {
                        self.push(i, j, Ek::Session);
                    }
                }
                if a.complete_time < b.invoke_time {
                    self.push(i, j, Ek::Realtime);
                }
            }
        }
    }
}

/// All edges of a completion: chains in `ctx`, one pick per site.
pub(crate) fn edges(ctx: &Ctx<'_>, sites: &[Site], picks: &[&Vec<Option<usize>>]) -> Vec<Edge> {
    let mut b = Builder {
        ctx,
        edges: Vec::new(),
    };
    b.ww();
    for (s, p) in sites.iter().zip(picks) {
        b.site(s, p);
    }
    b.order();
    b.edges
}
