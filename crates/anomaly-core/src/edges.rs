//! Dependency edges in compact form. Full justifications are built only
//! for witness edges (see `proof.rs`).

use crate::store::NONE;
use anomaly_history::{EdgeKind, EdgeSource, Pred, RuleId};

/// Edge label used by the search: kind plus, for anti-dependencies, tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Label {
    Ww = 0,
    Wr = 1,
    RwItem = 2,
    RwPred = 3,
    Process = 4,
    Session = 5,
    Realtime = 6,
}

impl Label {
    pub(crate) fn bit(self) -> u8 {
        1 << (self as u8)
    }

    pub(crate) fn is_rw(self) -> bool {
        matches!(self, Label::RwItem | Label::RwPred)
    }

    pub(crate) fn is_order(self) -> bool {
        matches!(self, Label::Process | Label::Session | Label::Realtime)
    }

    pub(crate) fn kind(self) -> EdgeKind {
        match self {
            Label::Ww => EdgeKind::Ww,
            Label::Wr => EdgeKind::Wr,
            Label::RwItem | Label::RwPred => EdgeKind::Rw,
            Label::Process => EdgeKind::Process,
            Label::Session => EdgeKind::Session,
            Label::Realtime => EdgeKind::Realtime,
        }
    }
}

/// Bit mask of the data labels.
pub(crate) const DATA: u8 = 0b1111;

/// Compact reason for an edge. Version indices count `absent` as 0.
#[derive(Debug, Clone)]
pub(crate) struct Why {
    pub(crate) rule: RuleId,
    /// Row index, or `NONE` for order edges.
    pub(crate) row: u32,
    pub(crate) pred: Option<Pred>,
    /// Version the read observed, or the earlier version of a `ww` edge.
    pub(crate) observed: u32,
    /// Candidate interval (H3).
    pub(crate) cand: Option<(u32, u32)>,
    /// Write index of an unobserved successor, or `NONE`.
    pub(crate) tail: u32,
    /// Operation indices: the edge's source and target transactions.
    pub(crate) ops: [u64; 2],
}

impl Why {
    pub(crate) fn new(rule: RuleId, row: u32, ops: [u64; 2]) -> Why {
        Why {
            rule,
            row,
            pred: None,
            observed: NONE,
            cand: None,
            tail: NONE,
            ops,
        }
    }
}

/// One edge between transaction indices.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edge {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) label: Label,
    pub(crate) source: EdgeSource,
    pub(crate) why: u32,
}

/// All edges and their reasons.
#[derive(Debug, Default)]
pub(crate) struct Edges {
    pub(crate) list: Vec<Edge>,
    pub(crate) whys: Vec<Why>,
}

impl Edges {
    /// Add an edge; self-loops are dropped.
    pub(crate) fn add(&mut self, from: u32, to: u32, label: Label, source: EdgeSource, why: Why) {
        if from == to || from == NONE || to == NONE {
            return;
        }
        let w = u32::try_from(self.whys.len()).unwrap_or(NONE);
        self.whys.push(why);
        self.list.push(Edge {
            from,
            to,
            label,
            source,
            why: w,
        });
    }

    /// Sort and keep the first edge per (from, to, label).
    pub(crate) fn finish(&mut self) {
        self.list
            .sort_unstable_by_key(|e| (e.from, e.to, e.label, e.why));
        self.list
            .dedup_by(|b, a| a.from == b.from && a.to == b.to && a.label == b.label);
    }

    pub(crate) fn predicate_count(&self) -> u64 {
        self.list
            .iter()
            .filter(|e| e.source == EdgeSource::Predicate)
            .count() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_dedup() {
        assert!(Label::RwPred.is_rw());
        assert!(Label::Realtime.is_order());
        assert_eq!(Label::Session.kind(), EdgeKind::Session);
        assert_eq!(Label::Wr.bit(), 2);
        let mut e = Edges::default();
        let w = || Why::new(RuleId::ItemWw, 0, [0, 0]);
        e.add(1, 1, Label::Ww, EdgeSource::Item, w());
        e.add(1, 2, Label::Ww, EdgeSource::Item, w());
        e.add(1, 2, Label::Ww, EdgeSource::Item, w());
        e.add(1, 2, Label::RwPred, EdgeSource::Predicate, w());
        e.finish();
        assert_eq!(e.list.len(), 2);
        assert_eq!(e.list[0].why, 0);
        assert_eq!(e.predicate_count(), 1);
    }
}
