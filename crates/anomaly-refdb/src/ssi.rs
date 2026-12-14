//! SIREAD markers and rw-antidependency flags for serializable snapshot
//! isolation. The rule is Cahill's conservative one: a transaction that
//! holds both an incoming and an outgoing rw-antidependency with a
//! non-aborted, concurrent transaction is a pivot, and the transaction
//! whose operation created the second edge is aborted. With no pivot among
//! committed transactions, every cycle (which under snapshot isolation
//! needs two consecutive rw-antidependencies between concurrent
//! transactions) is prevented.

use crate::locks::Range;
use crate::store::TxnId;
use std::collections::{BTreeMap, BTreeSet};

/// SIREAD markers and pivot flags.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SsiTracker {
    items: BTreeMap<(u16, u64), BTreeSet<TxnId>>,
    ranges: Vec<(TxnId, u16, Range)>,
    inbound: BTreeSet<TxnId>,
    outbound: BTreeSet<TxnId>,
}

impl SsiTracker {
    /// `r` read row `id` of `tbl`.
    pub fn record_item(&mut self, r: TxnId, tbl: u16, id: u64) {
        self.items.entry((tbl, id)).or_default().insert(r);
    }

    /// `r` scanned `range` of `tbl`.
    pub fn record_range(&mut self, r: TxnId, tbl: u16, range: Range) {
        if !self.ranges.contains(&(r, tbl, range)) {
            self.ranges.push((r, tbl, range));
        }
    }

    /// Readers other than `w` whose markers cover a write of row `id` that
    /// touches the `(attr, grp)` values in `touch` (old and new version).
    pub fn readers(&self, w: TxnId, tbl: u16, id: u64, touch: &[(i64, i16)]) -> BTreeSet<TxnId> {
        let mut out: BTreeSet<TxnId> = self
            .items
            .get(&(tbl, id))
            .into_iter()
            .flatten()
            .copied()
            .filter(|r| *r != w)
            .collect();
        for (r, t, range) in &self.ranges {
            let hit = match range {
                Range::Table => true,
                Range::Pred(p) => touch.iter().any(|&(a, g)| p.sat(a, g)),
            };
            if *r != w && *t == tbl && hit {
                out.insert(*r);
            }
        }
        out
    }

    /// Record `r -rw-> w`. Returns true if either end is now a pivot.
    pub fn add_edge(&mut self, r: TxnId, w: TxnId) -> bool {
        if r == w {
            return false;
        }
        self.outbound.insert(r);
        self.inbound.insert(w);
        self.is_pivot(r) || self.is_pivot(w)
    }

    fn is_pivot(&self, t: TxnId) -> bool {
        self.inbound.contains(&t) && self.outbound.contains(&t)
    }

    /// Transactions holding markers or flags.
    pub fn tracked(&self) -> BTreeSet<TxnId> {
        let mut s: BTreeSet<TxnId> = self.items.values().flatten().copied().collect();
        s.extend(self.ranges.iter().map(|(r, _, _)| *r));
        s.extend(self.inbound.iter().copied());
        s.extend(self.outbound.iter().copied());
        s
    }

    /// Drop all state of `t` (aborted, or committed and no longer
    /// concurrent with any present or future transaction).
    pub fn forget(&mut self, t: TxnId) {
        self.items.retain(|_, s| {
            s.remove(&t);
            !s.is_empty()
        });
        self.ranges.retain(|(r, _, _)| *r != t);
        self.inbound.remove(&t);
        self.outbound.remove(&t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::Pred;

    #[test]
    fn markers_edges_and_pivots() {
        let mut s = SsiTracker::default();
        s.record_item(1, 0, 7);
        s.record_range(
            2,
            0,
            Range::Pred(Pred {
                lo: Some(3),
                hi: None,
                grp: None,
            }),
        );
        s.record_range(4, 1, Range::Table);
        s.record_range(4, 1, Range::Table);
        assert_eq!(s.readers(9, 0, 7, &[(0, 0)]), [1].into());
        assert_eq!(s.readers(9, 0, 8, &[(0, 0), (3, 0)]), [2].into());
        assert_eq!(s.readers(1, 0, 7, &[]), BTreeSet::new());
        assert_eq!(s.readers(9, 1, 1, &[]), [4].into());
        assert!(!s.add_edge(1, 1));
        assert!(!s.add_edge(1, 2));
        assert!(s.add_edge(2, 3), "2 now has in and out");
        assert_eq!(s.tracked(), [1, 2, 3, 4].into());
        for t in [1, 2, 3, 4] {
            s.forget(t);
        }
        assert_eq!(s, SsiTracker::default());
    }
}
