//! The step-level state machine. An [`Engine`] advances by one
//! [`Action`] at a time; [`Engine::enabled`] lists every action possible
//! in the current state, so a scheduler can pick one (see [`crate::run`])
//! or an explorer can try them all (see [`crate::explore`]).

use crate::config::{ClientTxn, EngineConfig, Level};
use crate::hooks::Hooks;
use crate::locks::LockTable;
use crate::replica::Replicas;
use crate::ssi::SsiTracker;
use crate::store::{Store, TxnId};
use crate::truth::{GroundTruth, Recorder};
use crate::txn::{Proc, Txn};
use anomaly_history::Header;
use anomaly_history::io::History;
use std::collections::{BTreeMap, BTreeSet};

/// What happens at a transaction's commit step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fate {
    /// Commit and acknowledge.
    Commit,
    /// The client rolls back instead (`fail`, error `client-abort`).
    ClientAbort,
    /// Commit, but the acknowledgement is lost (`info`).
    AckLost,
}

/// One engine transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Client slot `slot` runs its next micro-operation, or commits when
    /// all have run (`fate` matters only then).
    Step {
        /// Client slot.
        slot: usize,
        /// Outcome of a commit step.
        fate: Fate,
    },
    /// Abort a transaction on a deadlock cycle. While a deadlock exists
    /// these are the only enabled actions.
    Victim(TxnId),
    /// Replica `replica` applies commit `seq` of the commit log.
    Apply {
        /// Replica number.
        replica: u8,
        /// Commit sequence number.
        seq: u32,
    },
}

/// Deterministic multi-version engine.
#[derive(Debug, Clone)]
pub struct Engine {
    pub(crate) level: Level,
    /// Dirty writes at read-uncommitted ([`EngineConfig::dirty_writes`]).
    pub(crate) dirty_writes: bool,
    pub(crate) hooks: Hooks,
    pub(crate) header: Header,
    pub(crate) indexed: Vec<bool>,
    pub(crate) clock: u64,
    pub(crate) store: Store,
    pub(crate) txns: Vec<Txn>,
    pub(crate) procs: Vec<Proc>,
    pub(crate) locks: LockTable,
    pub(crate) ssi: SsiTracker,
    pub(crate) replicas: Replicas,
    pub(crate) rec: Recorder,
}

impl Engine {
    /// Engine with `slots` client slots and no work queued.
    pub fn new(cfg: &EngineConfig, slots: usize) -> Self {
        let mut header = cfg.header.clone();
        header.target = cfg.target_label();
        let indexed = header
            .tables
            .iter()
            .map(|t| header.indexed.contains(t))
            .collect();
        Engine {
            level: cfg.level,
            dirty_writes: cfg.dirty_writes_active(),
            hooks: Hooks::new(&cfg.mutations, cfg.knobs),
            store: Store::new(header.tables.len()),
            header,
            indexed,
            clock: 0,
            txns: Vec::new(),
            procs: (0..slots).map(Proc::new).collect(),
            locks: LockTable::default(),
            ssi: SsiTracker::default(),
            replicas: Replicas::new(cfg.replicas),
            rec: Recorder::default(),
        }
    }

    /// Queue a transaction on a client slot.
    pub fn push(&mut self, slot: usize, txn: ClientTxn) {
        if let Some(p) = self.procs.get_mut(slot) {
            p.queue.push_back(txn);
        }
    }

    /// Whether a slot has nothing running and nothing queued.
    pub fn idle(&self, slot: usize) -> bool {
        self.procs
            .get(slot)
            .is_none_or(|p| p.cur.is_none() && p.queue.is_empty())
    }

    /// Whether the slot's next step is a commit step.
    pub fn at_commit(&self, slot: usize) -> bool {
        self.procs
            .get(slot)
            .and_then(|p| p.cur.as_ref())
            .is_some_and(|r| r.next >= r.plan.mops.len())
    }

    /// Logical clock (one tick per applied action).
    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// Every action possible now, in a fixed order. Empty when no client
    /// has work left (pending replica applies alone do not count).
    pub fn enabled(&self) -> Vec<Action> {
        let mut steps = Vec::new();
        let mut waits: BTreeMap<TxnId, BTreeSet<TxnId>> = BTreeMap::new();
        for slot in 0..self.procs.len() {
            if self.idle(slot) {
                continue;
            }
            let blockers = self.blockers(slot);
            if blockers.is_empty() {
                steps.push(Action::Step {
                    slot,
                    fate: Fate::Commit,
                });
            } else if let Some(t) = self.procs[slot].cur.as_ref().map(|r| r.txn) {
                waits.insert(t, blockers);
            }
        }
        let victims = on_cycles(&waits);
        if !victims.is_empty() {
            return victims.into_iter().map(Action::Victim).collect();
        }
        if steps.is_empty() {
            return steps;
        }
        for r in 0..self.replicas.count() {
            for seq in self.replicas.eligible(r, self.hooks.replica_reorders()) {
                steps.push(Action::Apply { replica: r, seq });
            }
        }
        steps
    }

    /// Apply one action. Actions not in [`Engine::enabled`] are applied
    /// as best they can be; callers should not rely on that.
    pub fn apply(&mut self, a: Action) {
        self.clock += 1;
        match a {
            Action::Step { slot, fate } => self.step(slot, fate),
            Action::Victim(t) => self.abort(t, crate::txn::TxnError::Deadlock),
            Action::Apply { replica, seq } => self.replicas.apply(replica, seq),
        }
    }

    /// The history and ground truth so far.
    pub fn snapshot(&self) -> (History, GroundTruth) {
        let mut truth = self.rec.truth.clone();
        for (k, row) in self.store.all() {
            let toks: Vec<_> = row
                .versions
                .iter()
                .filter(|v| v.visible_from.is_some())
                .map(|v| v.tok)
                .collect();
            if !toks.is_empty() {
                truth.order.insert(k, toks);
            }
        }
        truth.replica_orders = self.replicas.orders();
        let h = History {
            header: self.header.clone(),
            ops: self.rec.ops.clone(),
        };
        (h, truth)
    }
}

/// Transactions that lie on a cycle of the waits-for graph.
fn on_cycles(waits: &BTreeMap<TxnId, BTreeSet<TxnId>>) -> Vec<TxnId> {
    let mut out = Vec::new();
    for &start in waits.keys() {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<TxnId> = waits[&start].iter().copied().collect();
        while let Some(n) = stack.pop() {
            if n == start {
                out.push(start);
                break;
            }
            if seen.insert(n)
                && let Some(next) = waits.get(&n)
            {
                stack.extend(next.iter().copied());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::on_cycles;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn cycle_members() {
        let mut w: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        w.insert(1, [2].into());
        w.insert(2, [1].into());
        w.insert(3, [1].into());
        assert_eq!(on_cycles(&w), [1, 2]);
        w.remove(&2);
        assert_eq!(on_cycles(&w), Vec::<u32>::new());
    }
}
