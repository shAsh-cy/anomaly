//! Row and range locks with blocking. Shared range locks protect predicate
//! reads under two-phase locking; exclusive row locks protect writes and
//! locking reads at every level.

use crate::store::TxnId;
use anomaly_history::Pred;
use std::collections::{BTreeMap, BTreeSet};

/// Lock mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Mode {
    Shared,
    Exclusive,
}

/// What a range lock covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Range {
    /// Every row of the table (a sequential scan of an unindexed table).
    Table,
    /// Rows whose `attr` and `grp` satisfy the predicate (an index range).
    Pred(Pred),
}

impl Range {
    fn covers(self, touch: &[(i64, i16)]) -> bool {
        match self {
            Range::Table => true,
            Range::Pred(p) => touch.iter().any(|&(a, g)| p.sat(a, g)),
        }
    }
}

/// A lock a micro-operation needs before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LockReq {
    /// A row lock by primary key. `touch` lists the `(attr, grp)` values
    /// the holder reads or writes, so range locks can detect conflicts.
    Row {
        tbl: u16,
        id: u64,
        mode: Mode,
        touch: Vec<(i64, i16)>,
    },
    /// A shared range lock.
    Range { tbl: u16, range: Range },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    mode: Mode,
    touch: Vec<(i64, i16)>,
}

/// Lock table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct LockTable {
    rows: BTreeMap<(u16, u64), BTreeMap<TxnId, Held>>,
    ranges: Vec<(TxnId, u16, Range)>,
}

impl LockTable {
    /// Transactions other than `me` whose locks conflict with `reqs`.
    pub fn blockers(&self, me: TxnId, reqs: &[LockReq]) -> BTreeSet<TxnId> {
        let mut out = BTreeSet::new();
        for r in reqs {
            match r {
                LockReq::Row {
                    tbl,
                    id,
                    mode,
                    touch,
                } => {
                    self.row_conflicts(me, *tbl, *id, *mode, &mut out);
                    if *mode == Mode::Exclusive {
                        for (h, t, range) in &self.ranges {
                            if *h != me && t == tbl && range.covers(touch) {
                                out.insert(*h);
                            }
                        }
                    }
                }
                LockReq::Range { tbl, range } => {
                    for ((t, _), holders) in &self.rows {
                        if t != tbl {
                            continue;
                        }
                        for (h, held) in holders {
                            if *h != me && held.mode == Mode::Exclusive && range.covers(&held.touch)
                            {
                                out.insert(*h);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn row_conflicts(&self, me: TxnId, tbl: u16, id: u64, mode: Mode, out: &mut BTreeSet<TxnId>) {
        if let Some(holders) = self.rows.get(&(tbl, id)) {
            for (h, held) in holders {
                if *h != me && (mode == Mode::Exclusive || held.mode == Mode::Exclusive) {
                    out.insert(*h);
                }
            }
        }
    }

    /// Grant `reqs` to `me`. Callers check [`LockTable::blockers`] first.
    pub fn acquire(&mut self, me: TxnId, reqs: Vec<LockReq>) {
        for r in reqs {
            match r {
                LockReq::Row {
                    tbl,
                    id,
                    mode,
                    touch,
                } => {
                    let held = self
                        .rows
                        .entry((tbl, id))
                        .or_default()
                        .entry(me)
                        .or_insert(Held {
                            mode,
                            touch: Vec::new(),
                        });
                    held.mode = held.mode.max(mode);
                    for t in touch {
                        if !held.touch.contains(&t) {
                            held.touch.push(t);
                        }
                    }
                }
                LockReq::Range { tbl, range } => {
                    if !self.ranges.contains(&(me, tbl, range)) {
                        self.ranges.push((me, tbl, range));
                    }
                }
            }
        }
    }

    /// Release every lock of `me`.
    pub fn release(&mut self, me: TxnId) {
        self.rows.retain(|_, holders| {
            holders.remove(&me);
            !holders.is_empty()
        });
        self.ranges.retain(|(h, _, _)| *h != me);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64, mode: Mode, touch: Vec<(i64, i16)>) -> LockReq {
        LockReq::Row {
            tbl: 0,
            id,
            mode,
            touch,
        }
    }

    #[test]
    fn row_and_range_conflicts() {
        let mut l = LockTable::default();
        l.acquire(1, vec![row(5, Mode::Shared, vec![])]);
        assert!(l.blockers(2, &[row(5, Mode::Shared, vec![])]).is_empty());
        assert_eq!(
            l.blockers(2, &[row(5, Mode::Exclusive, vec![])]),
            [1].into()
        );
        let p = Pred {
            lo: Some(2),
            hi: None,
            grp: None,
        };
        l.acquire(
            3,
            vec![LockReq::Range {
                tbl: 0,
                range: Range::Pred(p),
            }],
        );
        assert!(
            l.blockers(2, &[row(6, Mode::Exclusive, vec![(1, 0)])])
                .is_empty()
        );
        assert_eq!(
            l.blockers(2, &[row(6, Mode::Exclusive, vec![(1, 0), (2, 0)])]),
            [3].into()
        );
        l.acquire(2, vec![row(7, Mode::Exclusive, vec![(4, 0)])]);
        let table = LockReq::Range {
            tbl: 0,
            range: Range::Table,
        };
        assert_eq!(l.blockers(9, std::slice::from_ref(&table)), [2].into());
        assert_eq!(
            l.blockers(
                9,
                &[LockReq::Range {
                    tbl: 0,
                    range: Range::Pred(p)
                }]
            ),
            [2].into()
        );
        l.acquire(2, vec![row(7, Mode::Shared, vec![(0, 0)])]);
        l.release(2);
        assert!(l.blockers(9, &[table]).is_empty());
        l.release(1);
        l.release(3);
        assert_eq!(l, LockTable::default());
    }
}
