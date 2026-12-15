//! Locks each micro-operation needs, and which transactions block it.

use crate::config::Endpoint;
use crate::engine::Engine;
use crate::level::{LockingRead, policy};
use crate::locks::{LockReq, Mode};
use crate::store::TxnId;
use crate::view::View;
use anomaly_history::Mop;
use std::collections::BTreeSet;

/// Placeholder id for a transaction that has not started; it holds no
/// locks.
const NOT_STARTED: TxnId = TxnId::MAX;

/// Whether a micro-operation is a locking read.
pub(crate) fn is_locking(m: &Mop) -> bool {
    matches!(m, Mop::R { lock: true, .. } | Mop::Pr { lock: true, .. })
}

impl Engine {
    /// Transactions blocking the next step of `slot` (empty when it can
    /// run).
    pub(crate) fn blockers(&self, slot: usize) -> BTreeSet<TxnId> {
        let p = &self.procs[slot];
        let (t, ep, mop) = match &p.cur {
            Some(r) => (
                Some(r.txn),
                self.txns[r.txn as usize].endpoint,
                r.plan.mops.get(r.next),
            ),
            None => match p.queue.front() {
                Some(c) => (None, c.endpoint.unwrap_or_default(), c.mops.first()),
                None => (None, Endpoint::Primary, None),
            },
        };
        let Some(mop) = mop else {
            return BTreeSet::new();
        };
        if matches!(ep, Endpoint::Replica(_)) {
            return BTreeSet::new();
        }
        let reqs = self.lock_plan(t, ep, mop, self.clock + 1);
        self.locks.blockers(t.unwrap_or(NOT_STARTED), &reqs)
    }

    /// `(attr, grp)` of every live latest committed (or own) version of
    /// row `id`.
    fn live_attrs(&self, t: TxnId, tbl: u16, id: u64) -> Vec<(i64, i16)> {
        self.store
            .rows_of(tbl, id)
            .filter_map(|(_, row)| row.get(row.latest_committed(t)))
            .filter(|v| !v.dead)
            .map(|v| (v.attr, v.grp))
            .collect()
    }

    /// View a locking read uses.
    pub(crate) fn locking_view(&self, t: Option<TxnId>, ep: Endpoint, now: u64) -> View {
        match policy(self.level).locking_read() {
            LockingRead::Latest => View::Committed,
            LockingRead::SnapshotChecked => self.plain_view(t, ep, now),
        }
    }

    fn x_row(&self, t: TxnId, tbl: u16, id: u64, extra: Option<(i64, i16)>) -> LockReq {
        let mut touch = self.live_attrs(t, tbl, id);
        touch.extend(extra);
        LockReq::Row {
            tbl,
            id,
            mode: Mode::Exclusive,
            touch,
        }
    }

    /// Locks `mop` needs when run by `t` (or a transaction about to start)
    /// at clock `now`.
    pub(crate) fn lock_plan(
        &self,
        t: Option<TxnId>,
        ep: Endpoint,
        mop: &Mop,
        now: u64,
    ) -> Vec<LockReq> {
        if self.dirty_writes {
            // Read-uncommitted with dirty writes: no lock is ever taken.
            return Vec::new();
        }
        let me = t.unwrap_or(NOT_STARTED);
        let two_phase = policy(self.level).shared_locks();
        let weak = self.hooks.weak_locking_read();
        match *mop {
            Mop::R { tbl, id, lock, .. } => {
                if lock && !weak {
                    vec![self.x_row(me, tbl, id, None)]
                } else if two_phase {
                    vec![LockReq::Row {
                        tbl,
                        id,
                        mode: Mode::Shared,
                        touch: Vec::new(),
                    }]
                } else {
                    Vec::new()
                }
            }
            Mop::Pr {
                tbl, pred, lock, ..
            } => {
                let mut v = Vec::new();
                if two_phase {
                    v.push(LockReq::Range {
                        tbl,
                        range: self.range_for(tbl, pred),
                    });
                }
                if lock && !weak {
                    let view = self.locking_view(t, ep, now);
                    let ids: BTreeSet<u64> = self
                        .scan(me, tbl, pred, view, now)
                        .rows
                        .iter()
                        .map(|r| r.id)
                        .collect();
                    v.extend(ids.into_iter().map(|id| self.x_row(me, tbl, id, None)));
                }
                v
            }
            Mop::Agg { tbl, pred, .. } if two_phase => vec![LockReq::Range {
                tbl,
                range: self.range_for(tbl, pred),
            }],
            Mop::Agg { .. } => Vec::new(),
            Mop::Ap { tbl, id, .. } | Mop::Del { tbl, id, .. } => {
                vec![self.x_row(me, tbl, id, None)]
            }
            Mop::Mv { tbl, id, attr, .. } => {
                let mut touch = self.live_attrs(me, tbl, id);
                let moved: Vec<_> = touch.iter().map(|&(_, g)| (attr, g)).collect();
                touch.extend(moved);
                vec![LockReq::Row {
                    tbl,
                    id,
                    mode: Mode::Exclusive,
                    touch,
                }]
            }
            Mop::Ins {
                tbl, id, attr, grp, ..
            } => vec![self.x_row(me, tbl, id, Some((attr, grp)))],
            Mop::Ups {
                tbl, id, attr, grp, ..
            } => {
                if self.hooks.upsert_checks_snapshot()
                    && self
                        .first_live(me, tbl, id, self.plain_view(t, ep, now))
                        .is_none()
                {
                    // P5: the check saw no row, so no lock is waited for.
                    Vec::new()
                } else {
                    vec![self.x_row(me, tbl, id, Some((attr, grp)))]
                }
            }
        }
    }
}
