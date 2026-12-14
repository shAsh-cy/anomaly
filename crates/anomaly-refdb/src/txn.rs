//! Transactions, client slots, and the begin, step, commit and abort
//! transitions.

use crate::config::{ClientTxn, Endpoint};
use crate::engine::{Engine, Fate};
use crate::store::{RowKey, TxnId};
use anomaly_history::{Mop, OpType};
use std::collections::VecDeque;
use std::fmt;

/// Why a transaction failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TxnError {
    UniqueViolation,
    SerializationFailure,
    Deadlock,
    ReadOnlyReplica,
    ClientAbort,
}

impl fmt::Display for TxnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TxnError::UniqueViolation => "unique-violation",
            TxnError::SerializationFailure => "serialization-failure",
            TxnError::Deadlock => "deadlock",
            TxnError::ReadOnlyReplica => "read-only-replica",
            TxnError::ClientAbort => "client-abort",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Active,
    Committed,
    Aborted,
}

/// Engine-side transaction state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Txn {
    pub slot: usize,
    pub status: Status,
    pub endpoint: Endpoint,
    /// Transaction-wide snapshot clock, once fixed.
    pub snapshot: Option<u64>,
    /// Transaction-wide replica view (applied count), once fixed.
    pub replica_upto: Option<u32>,
    /// Physical rows written, in first-write order.
    pub written: Vec<RowKey>,
    /// Commit-log sequence number (writing transactions only).
    pub seq: Option<u32>,
    pub commit_ts: Option<u64>,
}

/// A transaction in progress on a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Running {
    pub txn: TxnId,
    /// The submitted transaction; results are filled in as it runs.
    pub plan: ClientTxn,
    pub next: usize,
}

/// A client slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Proc {
    /// History process number; a slot gets a fresh one after an `info`.
    pub hist: u32,
    pub session: u32,
    pub queue: VecDeque<ClientTxn>,
    pub cur: Option<Running>,
}

impl Proc {
    pub fn new(slot: usize) -> Self {
        let n = u32::try_from(slot).unwrap_or(u32::MAX);
        Proc {
            hist: n,
            session: n,
            queue: VecDeque::new(),
            cur: None,
        }
    }
}

impl Engine {
    pub(crate) fn step(&mut self, slot: usize, fate: Fate) {
        if self.procs.get(slot).is_none_or(|p| p.cur.is_none()) && !self.begin(slot) {
            return;
        }
        let Some(run) = self.procs[slot].cur.as_ref() else {
            return;
        };
        let (t, next) = (run.txn, run.next);
        let Some(mop) = run.plan.mops.get(next).cloned() else {
            self.commit(t, fate);
            return;
        };
        match self.exec(t, next, &mop) {
            Ok(done) => {
                if let Some(run) = self.procs[slot].cur.as_mut() {
                    run.plan.mops[next] = done;
                    run.next += 1;
                }
            }
            Err(e) => self.abort(t, e),
        }
    }

    /// Start the slot's next queued transaction. Returns false if none.
    fn begin(&mut self, slot: usize) -> bool {
        let Some(p) = self.procs.get_mut(slot) else {
            return false;
        };
        let Some(plan) = p.queue.pop_front() else {
            return false;
        };
        let session = plan.session.unwrap_or(p.session);
        let endpoint = plan.endpoint.unwrap_or_default();
        let label = plan.endpoint.map(Endpoint::label);
        let t = self
            .rec
            .invoke(p.hist, session, label, &plan.mops, self.clock);
        p.cur = Some(Running {
            txn: t,
            plan,
            next: 0,
        });
        self.txns.push(Txn {
            slot,
            status: Status::Active,
            endpoint,
            snapshot: None,
            replica_upto: None,
            written: Vec::new(),
            seq: None,
            commit_ts: None,
        });
        true
    }

    fn mops_of(&self, t: TxnId) -> Vec<Mop> {
        let slot = self.txns[t as usize].slot;
        self.procs[slot]
            .cur
            .as_ref()
            .map_or_else(Vec::new, |r| r.plan.mops.clone())
    }

    fn commit(&mut self, t: TxnId, fate: Fate) {
        if fate == Fate::ClientAbort {
            self.abort(t, TxnError::ClientAbort);
            return;
        }
        let ts = self.clock;
        let written = self.txns[t as usize].written.clone();
        for (k, key) in written.iter().enumerate() {
            let at = ts + self.hooks.commit_visibility(k as u64);
            self.publish(*key, t, at);
        }
        if !written.is_empty() {
            self.txns[t as usize].seq = Some(self.replicas.push(t, &written));
        }
        let x = &mut self.txns[t as usize];
        x.status = Status::Committed;
        x.commit_ts = Some(ts);
        self.locks.release(t);
        let mops = self.mops_of(t);
        let (kind, err) = if fate == Fate::AckLost {
            (OpType::Info, Some("commit-ack-lost".to_string()))
        } else {
            (OpType::Ok, None)
        };
        if let Some(tt) = self.rec.txn_mut(t) {
            tt.committed = true;
            tt.commit_ts = Some(ts);
        }
        self.rec.complete(t, kind, &mops, self.clock, err);
        self.finish_slot(t, fate == Fate::AckLost);
        self.prune_ssi();
    }

    /// Make every version `t` wrote to `key` visible from clock `at`.
    fn publish(&mut self, key: RowKey, t: TxnId, at: u64) {
        let Some(row) = self.store.row_mut(key) else {
            return;
        };
        for v in row.versions.iter_mut().filter(|v| v.writer == t) {
            v.visible_from = Some(at);
            if let Some(vt) = self.rec.truth.versions.get_mut(&v.tok) {
                vt.visible_from = Some(at);
            }
        }
    }

    pub(crate) fn abort(&mut self, t: TxnId, e: TxnError) {
        if self
            .txns
            .get(t as usize)
            .is_none_or(|x| x.status != Status::Active)
        {
            return;
        }
        let written = self.txns[t as usize].written.clone();
        if self.hooks.abort_leaks() {
            for key in &written {
                self.publish(*key, t, self.clock);
            }
        } else {
            self.store.discard(&written, t);
        }
        self.txns[t as usize].status = Status::Aborted;
        self.locks.release(t);
        self.ssi.forget(t);
        let mops = self.mops_of(t);
        self.rec
            .complete(t, OpType::Fail, &mops, self.clock, Some(e.to_string()));
        self.finish_slot(t, false);
    }

    fn finish_slot(&mut self, t: TxnId, crashed: bool) {
        let n = u32::try_from(self.procs.len()).unwrap_or(u32::MAX);
        let slot = self.txns[t as usize].slot;
        if let Some(p) = self.procs.get_mut(slot) {
            p.cur = None;
            if crashed {
                // Jepsen convention: a process with an indeterminate
                // operation never issues another one.
                p.hist = p.hist.saturating_add(n);
            }
        }
    }

    /// Forget SSI state of committed transactions that no present or
    /// future transaction can be concurrent with.
    fn prune_ssi(&mut self) {
        let mut horizon = self.hooks.snapshot_clock(self.clock);
        for x in &self.txns {
            if x.status == Status::Active {
                horizon = horizon.min(x.snapshot.unwrap_or(0));
            }
        }
        for t in self.ssi.tracked() {
            let x = &self.txns[t as usize];
            if x.status == Status::Committed && x.commit_ts.is_some_and(|c| c < horizon) {
                self.ssi.forget(t);
            }
        }
    }
}
