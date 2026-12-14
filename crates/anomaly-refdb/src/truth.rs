//! Ground truth (what the engine really did) and the recorder that builds
//! the client-visible history next to it.

use crate::store::{RowKey, TxnId};
use anomaly_history::{Mop, Op, OpType, Pred, Token};
use std::collections::BTreeMap;

/// The version of one physical row a read observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Seen {
    /// No version (the row did not exist for this read).
    Absent,
    /// The version created by this token (a tombstone if the token is a
    /// delete).
    Version(Token),
}

/// One read micro-operation and its exact version set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadTruth {
    /// Index of the micro-operation in the transaction.
    pub mop: usize,
    /// Table.
    pub tbl: u16,
    /// Primary key, for item reads.
    pub id: Option<u64>,
    /// Predicate for `pr` and `agg`; `None` for item reads.
    pub pred: Option<Pred>,
    /// Snapshot clock of the read, when it read a timestamped snapshot.
    pub view_ts: Option<u64>,
    /// Version observed for every physical row the read considered: for
    /// item reads, the rows with that id; for predicate reads and
    /// aggregates, every row of the table that existed. Rows not listed
    /// were `Absent`.
    pub versions: Vec<(RowKey, Seen)>,
}

/// Every version ever created, including aborted and intermediate ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionTruth {
    /// Physical row.
    pub row: RowKey,
    /// Writing transaction.
    pub writer: TxnId,
    /// Version this one was written over (`None` for an insert).
    pub prev: Option<Token>,
    /// `attr` of the version.
    pub attr: i64,
    /// `grp` of the row.
    pub grp: i16,
    /// Tombstone.
    pub dead: bool,
    /// Clock at which it was written.
    pub created: u64,
    /// Clock from which it was visible to later snapshots; `None` if it
    /// never became visible (aborted writer).
    pub visible_from: Option<u64>,
}

/// One transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxnTruth {
    /// History process.
    pub process: u32,
    /// Session.
    pub session: u32,
    /// Endpoint label, if any.
    pub endpoint: Option<String>,
    /// Index of the invoke line in the history.
    pub invoke_index: u64,
    /// History time of the invoke line.
    pub invoke_time: u64,
    /// History time of the completion line.
    pub complete_time: Option<u64>,
    /// Completion type written to the history.
    pub reported: Option<OpType>,
    /// Whether the transaction really committed (true for `info` whose
    /// commit happened).
    pub committed: bool,
    /// Error written to the history.
    pub error: Option<String>,
    /// Transaction-wide snapshot clock, when the level uses one.
    pub snapshot: Option<u64>,
    /// Commit clock.
    pub commit_ts: Option<u64>,
    /// Reads, in execution order.
    pub reads: Vec<ReadTruth>,
}

/// What really happened in a run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GroundTruth {
    /// Per physical row, the tokens of its visible versions in version
    /// order (committed writers, plus aborted writers under B6).
    pub order: BTreeMap<RowKey, Vec<Token>>,
    /// Every version created.
    pub versions: BTreeMap<Token, VersionTruth>,
    /// Transactions, indexed by [`TxnId`].
    pub txns: Vec<TxnTruth>,
    /// Per replica, the committed transactions in apply order.
    pub replica_orders: Vec<Vec<TxnId>>,
}

impl GroundTruth {
    /// The writer of a token.
    pub fn writer(&self, tok: Token) -> Option<TxnId> {
        self.versions.get(&tok).map(|v| v.writer)
    }

    /// Whether transaction `t` committed.
    pub fn committed(&self, t: TxnId) -> bool {
        self.txns.get(t as usize).is_some_and(|x| x.committed)
    }
}

/// Builds history lines and ground truth as the engine runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Recorder {
    pub ops: Vec<Op>,
    pub truth: GroundTruth,
}

/// History time of an event at `clock`; completions sort after invokes at
/// the same clock.
pub(crate) fn time(clock: u64, completion: bool) -> u64 {
    clock * 2 + u64::from(completion)
}

fn blank(mops: &[Mop]) -> Vec<Mop> {
    mops.iter()
        .cloned()
        .map(|mut m| {
            match &mut m {
                Mop::R { out, .. } | Mop::Ups { out, .. } => *out = None,
                Mop::Pr { out, .. } => *out = None,
                Mop::Agg { out, .. } => *out = None,
                Mop::Ap { .. } | Mop::Mv { .. } | Mop::Ins { .. } | Mop::Del { .. } => {}
            }
            m
        })
        .collect()
}

impl Recorder {
    /// Record an invoke; returns the new transaction's id.
    pub fn invoke(
        &mut self,
        process: u32,
        session: u32,
        endpoint: Option<String>,
        mops: &[Mop],
        clock: u64,
    ) -> TxnId {
        let index = self.ops.len() as u64;
        let t = time(clock, false);
        self.ops.push(Op {
            index,
            process,
            session,
            kind: OpType::Invoke,
            time: t,
            txn: blank(mops),
            endpoint: endpoint.clone(),
            error: None,
        });
        self.truth.txns.push(TxnTruth {
            process,
            session,
            endpoint,
            invoke_index: index,
            invoke_time: t,
            complete_time: None,
            reported: None,
            committed: false,
            error: None,
            snapshot: None,
            commit_ts: None,
            reads: Vec::new(),
        });
        u32::try_from(self.truth.txns.len() - 1).unwrap_or(u32::MAX)
    }

    /// Record a completion. `fail` and `info` lines carry the invoked
    /// micro-operations with unknown results.
    pub fn complete(
        &mut self,
        t: TxnId,
        kind: OpType,
        mops: &[Mop],
        clock: u64,
        error: Option<String>,
    ) {
        let Some(tt) = self.truth.txns.get_mut(t as usize) else {
            return;
        };
        let txn = if kind == OpType::Ok {
            mops.to_vec()
        } else {
            blank(mops)
        };
        let at = time(clock, true);
        tt.complete_time = Some(at);
        tt.reported = Some(kind);
        tt.error.clone_from(&error);
        self.ops.push(Op {
            index: self.ops.len() as u64,
            process: tt.process,
            session: tt.session,
            kind,
            time: at,
            txn,
            endpoint: tt.endpoint.clone(),
            error,
        });
    }

    pub fn txn_mut(&mut self, t: TxnId) -> Option<&mut TxnTruth> {
        self.truth.txns.get_mut(t as usize)
    }
}
