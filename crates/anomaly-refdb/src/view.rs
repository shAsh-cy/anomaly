//! Read views: which version of a row a statement sees.

use crate::config::Endpoint;
use crate::engine::Engine;
use crate::level::{ReadKind, Scope, policy};
use crate::store::{TxnId, Version};
use crate::truth::Seen;

/// A read view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    /// Versions committed before clock `ts`, plus the reader's own when
    /// `own` is set.
    At { ts: u64, own: bool },
    /// The latest committed version, plus the reader's own.
    Committed,
    /// The latest version present, committed or not.
    Dirty,
    /// Commits among the first `upto` applied on replica `r`.
    Replica { r: u8, upto: u32 },
}

impl View {
    pub fn ts(self) -> Option<u64> {
        match self {
            View::At { ts, .. } => Some(ts),
            _ => None,
        }
    }
}

pub(crate) fn seen_of(v: Option<&Version>) -> Seen {
    v.map_or(Seen::Absent, |v| Seen::Version(v.tok))
}

impl Engine {
    /// Whether `me` reading through `view` sees version `v`.
    pub(crate) fn sees(&self, v: &Version, view: View, me: TxnId) -> bool {
        match view {
            View::At { ts, own } => {
                (own && v.writer == me) || v.visible_from.is_some_and(|f| f < ts)
            }
            View::Committed => v.writer == me || v.visible_from.is_some(),
            View::Dirty => true,
            View::Replica { r, upto } => self
                .txns
                .get(v.writer as usize)
                .and_then(|w| w.seq)
                .is_some_and(|s| self.replicas.has(r, s, upto)),
        }
    }

    /// Fix the transaction-wide view at the first statement.
    pub(crate) fn fix_view(&mut self, t: TxnId) {
        let pol = policy(self.level);
        let now = self.clock;
        let snap = match pol.reads() {
            ReadKind::Snapshot => self.hooks.snapshot_clock(now),
            ReadKind::Dirty | ReadKind::Current => now,
        };
        let Some(x) = self.txns.get_mut(t as usize) else {
            return;
        };
        if pol.scope() != Scope::Txn || x.snapshot.is_some() {
            return;
        }
        x.snapshot = Some(snap);
        if let Endpoint::Replica(r) = x.endpoint {
            x.replica_upto = Some(self.replicas.applied(r));
        }
        if let Some(tt) = self.rec.txn_mut(t) {
            tt.snapshot = Some(snap);
        }
    }

    /// The view a plain read of `t` (or of a transaction about to start on
    /// `endpoint`) gets at clock `now`.
    pub(crate) fn plain_view(&self, t: Option<TxnId>, endpoint: Endpoint, now: u64) -> View {
        let pol = policy(self.level);
        let x = t.and_then(|t| self.txns.get(t as usize));
        let txn_scope = pol.scope() == Scope::Txn;
        if let Endpoint::Replica(r) = endpoint {
            let fixed = x.and_then(|x| x.replica_upto).filter(|_| txn_scope);
            return View::Replica {
                r,
                upto: fixed.unwrap_or_else(|| self.replicas.applied(r)),
            };
        }
        if self.hooks.read_dirty() {
            return View::Dirty;
        }
        match pol.reads() {
            ReadKind::Dirty => View::Dirty,
            ReadKind::Current => View::At { ts: now, own: true },
            ReadKind::Snapshot => {
                let fixed = x.and_then(|x| x.snapshot).filter(|_| txn_scope);
                View::At {
                    ts: fixed.unwrap_or_else(|| self.hooks.snapshot_clock(now)),
                    own: true,
                }
            }
        }
    }

    /// The snapshot a first-committer-wins write of `t` is checked against.
    pub(crate) fn write_snapshot(&self, t: TxnId) -> View {
        let ts = self
            .txns
            .get(t as usize)
            .and_then(|x| x.snapshot)
            .unwrap_or(self.clock);
        View::At { ts, own: true }
    }

    /// Whether `a` and `b` overlap in time: neither committed before the
    /// other's snapshot, and neither aborted.
    pub(crate) fn overlaps(&self, first: TxnId, second: TxnId) -> bool {
        use crate::txn::Status;
        let (Some(one), Some(two)) = (
            self.txns.get(first as usize),
            self.txns.get(second as usize),
        ) else {
            return false;
        };
        if one.status == Status::Aborted || two.status == Status::Aborted {
            return false;
        }
        let before = |commit: Option<u64>, snap: Option<u64>| matches!((commit, snap), (Some(c), Some(s)) if c < s);
        !before(one.commit_ts, two.snapshot) && !before(two.commit_ts, one.snapshot)
    }
}
