//! Item reads, predicate reads and aggregates, with the secondary index
//! model for indexed tables and SSI read tracking.

use crate::config::Endpoint;
use crate::decimal::sum_pow2;
use crate::engine::Engine;
use crate::level::{LockingRead, policy};
use crate::locks::Range;
use crate::store::{RowKey, TxnId, Version};
use crate::truth::{ReadTruth, Seen};
use crate::txn::{Status, TxnError};
use crate::view::{View, seen_of};
use anomaly_history::{AggFn, Pred, PredRow, Trace};

/// A matching row of a scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub id: u64,
    pub trace: Trace,
    pub attr: i64,
    pub wbit: u32,
    pub key: RowKey,
    pub idx: usize,
}

/// Result of scanning a table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Scan {
    pub rows: Vec<Hit>,
    pub seen: Vec<(RowKey, Seen)>,
    /// Index of the version each row's scan used.
    pub obs: Vec<(RowKey, Option<usize>)>,
}

fn sat(v: Option<&Version>, p: Pred) -> bool {
    v.is_some_and(|v| !v.dead && p.sat(v.attr, v.grp))
}

impl Engine {
    fn endpoint(&self, t: TxnId) -> Endpoint {
        self.txns
            .get(t as usize)
            .map_or_else(Endpoint::default, |x| x.endpoint)
    }

    /// Scan `tbl` for `pred` through `view` at clock `now`. Indexed tables
    /// answer through the modelled secondary index (hooks P3 and P4);
    /// unindexed ones by sequential scan.
    pub(crate) fn scan(&self, t: TxnId, tbl: u16, pred: Pred, view: View, now: u64) -> Scan {
        let indexed = self.indexed.get(usize::from(tbl)).copied().unwrap_or(false);
        let mut out = Scan::default();
        for (k, row) in self.store.table(tbl) {
            let mut i = row.last_where(|v| self.sees(v, view, t));
            if i.is_none() && matches!(view, View::At { .. }) && self.hooks.scan_sees_new_rows() {
                i = row.last_where(|v| v.visible_from.is_some());
            }
            if indexed
                && self.hooks.index_dead_entries()
                && let Some(j) = i.filter(|&j| j > 0 && row.versions[j].dead)
            {
                i = Some(j - 1);
            }
            let v = row.get(i);
            out.seen.push((k, seen_of(v)));
            out.obs.push((k, i));
            let Some(v) = v.filter(|v| !v.dead) else {
                continue;
            };
            let key_attr = if indexed && now < self.hooks.index_fix_at(v.created) {
                v.index_attr
            } else {
                v.attr
            };
            if pred.sat(key_attr, v.grp) {
                out.rows.push(Hit {
                    id: k.id,
                    trace: v.trace.clone(),
                    attr: v.attr,
                    wbit: v.wbit,
                    key: k,
                    idx: i.unwrap_or(0),
                });
            }
        }
        out
    }

    /// First physical row of `id` whose version in `view` is live.
    pub(crate) fn first_live(&self, t: TxnId, tbl: u16, id: u64, view: View) -> Option<RowKey> {
        self.store.rows_of(tbl, id).find_map(|(k, row)| {
            let i = row.last_where(|v| self.sees(v, view, t));
            row.get(i).filter(|v| !v.dead).map(|_| k)
        })
    }

    fn read_view(&self, t: TxnId, lock: bool) -> (View, bool) {
        let ep = self.endpoint(t);
        let locked = lock && !self.hooks.weak_locking_read();
        let view = if locked {
            self.locking_view(Some(t), ep, self.clock)
        } else {
            self.plain_view(Some(t), ep, self.clock)
        };
        let checked = locked && policy(self.level).locking_read() == LockingRead::SnapshotChecked;
        (view, checked)
    }

    /// A locking read under snapshot isolation fails if a returned row has
    /// a committed version newer than the snapshot.
    fn check_locked(&self, t: TxnId, obs: &[(RowKey, Option<usize>)]) -> Result<(), TxnError> {
        for (k, i) in obs {
            let Some(row) = self.store.row(*k) else {
                continue;
            };
            if i.is_some() && row.latest_committed(t) != *i {
                return Err(TxnError::SerializationFailure);
            }
        }
        Ok(())
    }

    pub(crate) fn read_item(
        &mut self,
        t: TxnId,
        mi: usize,
        tbl: u16,
        id: u64,
        lock: bool,
    ) -> Result<Trace, TxnError> {
        let (view, checked) = self.read_view(t, lock);
        let mut obs = Vec::new();
        let mut seen = Vec::new();
        let mut out = None;
        for (k, row) in self.store.rows_of(tbl, id) {
            let i = row.last_where(|v| self.sees(v, view, t));
            let v = row.get(i);
            if out.is_none() {
                out = v.filter(|v| !v.dead).map(|v| v.trace.clone());
            }
            seen.push((k, seen_of(v)));
            obs.push((k, i));
        }
        if checked {
            self.check_locked(t, &obs)?;
        }
        if self.tracks_rw(t) && self.hooks.siread_item() {
            self.ssi.record_item(t, tbl, id);
            self.rw_from_read(t, &obs, None)?;
        }
        self.record_read(t, mi, (tbl, Some(id)), None, view, seen);
        Ok(out.unwrap_or_default())
    }

    pub(crate) fn read_pred(
        &mut self,
        t: TxnId,
        mi: usize,
        tbl: u16,
        pred: Pred,
        lock: bool,
    ) -> Result<Vec<PredRow>, TxnError> {
        let (view, checked) = self.read_view(t, lock);
        let s = self.scan(t, tbl, pred, view, self.clock);
        if checked {
            let hits: Vec<_> = s.rows.iter().map(|h| (h.key, Some(h.idx))).collect();
            self.check_locked(t, &hits)?;
        }
        self.track_scan(t, tbl, pred, &s)?;
        let rows = s
            .rows
            .iter()
            .map(|h| PredRow {
                id: h.id,
                trace: h.trace.clone(),
                attr: h.attr,
            })
            .collect();
        self.record_read(t, mi, (tbl, None), Some(pred), view, s.seen);
        Ok(rows)
    }

    pub(crate) fn read_agg(
        &mut self,
        t: TxnId,
        mi: usize,
        tbl: u16,
        pred: Pred,
        func: AggFn,
    ) -> Result<String, TxnError> {
        let mut view = self.plain_view(Some(t), self.endpoint(t), self.clock);
        let indexed = self.indexed.get(usize::from(tbl)).copied().unwrap_or(false);
        if let (AggFn::Sum, true, Some(lag)) = (func, indexed, self.hooks.stale_sum_lag()) {
            // P7: the sum reads an index that lags the snapshot and does
            // not hold the transaction's own entries yet.
            let base = view.ts().unwrap_or(self.clock);
            view = View::At {
                ts: base.saturating_sub(lag),
                own: false,
            };
        }
        let s = self.scan(t, tbl, pred, view, self.clock);
        self.track_scan(t, tbl, pred, &s)?;
        let out = match func {
            AggFn::Count => s.rows.len().to_string(),
            AggFn::Sum => sum_pow2(s.rows.iter().map(|h| h.wbit)),
        };
        self.record_read(t, mi, (tbl, None), Some(pred), view, s.seen);
        Ok(out)
    }

    fn tracks_rw(&self, t: TxnId) -> bool {
        policy(self.level).tracks_rw() && !matches!(self.endpoint(t), Endpoint::Replica(_))
    }

    fn track_scan(&mut self, t: TxnId, tbl: u16, pred: Pred, s: &Scan) -> Result<(), TxnError> {
        if !self.tracks_rw(t) || !self.hooks.siread_range() {
            return Ok(());
        }
        let range = self.range_for(tbl, pred);
        self.ssi.record_range(t, tbl, range);
        self.rw_from_read(t, &s.obs, Some(range))
    }

    pub(crate) fn range_for(&self, tbl: u16, pred: Pred) -> Range {
        if self.indexed.get(usize::from(tbl)).copied().unwrap_or(false) {
            Range::Pred(pred)
        } else {
            Range::Table
        }
    }

    /// rw-antidependencies from reader `t` to the writers of versions newer
    /// than those it read. For a range, only writes that change whether
    /// the row matches, or that touch a matching row, count.
    fn rw_from_read(
        &mut self,
        t: TxnId,
        obs: &[(RowKey, Option<usize>)],
        range: Option<Range>,
    ) -> Result<(), TxnError> {
        let mut writers = Vec::new();
        for (k, i) in obs {
            let Some(row) = self.store.row(*k) else {
                continue;
            };
            let from = i.map_or(0, |i| i + 1);
            for j in from..row.versions.len() {
                let v = &row.versions[j];
                let prev = j.checked_sub(1).and_then(|p| row.versions.get(p));
                let relevant = match range {
                    None | Some(Range::Table) => true,
                    Some(Range::Pred(p)) => sat(prev, p) || sat(Some(v), p),
                };
                let w = v.writer;
                let live = self
                    .txns
                    .get(w as usize)
                    .is_some_and(|x| x.status != Status::Aborted);
                if relevant && live && w != t {
                    writers.push(w);
                }
            }
        }
        for w in writers {
            if self.overlaps(t, w) && self.ssi.add_edge(t, w) {
                return Err(TxnError::SerializationFailure);
            }
        }
        Ok(())
    }

    /// rw-antidependencies from readers whose markers cover a write by `t`.
    pub(crate) fn rw_from_write(
        &mut self,
        t: TxnId,
        tbl: u16,
        id: u64,
        touch: &[(i64, i16)],
    ) -> Result<(), TxnError> {
        if !policy(self.level).tracks_rw() {
            return Ok(());
        }
        for r in self.ssi.readers(t, tbl, id, touch) {
            if self.overlaps(r, t) && self.ssi.add_edge(r, t) {
                return Err(TxnError::SerializationFailure);
            }
        }
        Ok(())
    }

    fn record_read(
        &mut self,
        t: TxnId,
        mi: usize,
        (tbl, id): (u16, Option<u64>),
        pred: Option<Pred>,
        view: View,
        seen: Vec<(RowKey, Seen)>,
    ) {
        if let Some(tt) = self.rec.txn_mut(t) {
            tt.reads.push(ReadTruth {
                mop: mi,
                tbl,
                id,
                pred,
                view_ts: view.ts(),
                versions: seen,
            });
        }
    }
}
