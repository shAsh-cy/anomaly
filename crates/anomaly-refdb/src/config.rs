//! Engine configuration and the client transaction type.

use crate::mutation::Mutation;
use anomaly_history::{Header, Mop};

/// Isolation level the engine implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Level {
    /// Reads see the latest version, committed or not; writes take long
    /// write locks (PL-1).
    ReadUncommitted,
    /// Each statement reads a fresh snapshot; writes wait for row locks
    /// and apply to the latest committed version (PostgreSQL-like).
    ReadCommitted,
    /// One snapshot per transaction, first-committer-wins on write.
    SnapshotIsolation,
    /// Snapshot isolation plus rw-antidependency tracking with SIREAD
    /// row and range locks; a transaction that would get both an incoming
    /// and an outgoing rw-antidependency is aborted (Cahill's conservative
    /// rule).
    SerializableSnapshotIsolation,
    /// Strict two-phase locking with row locks, range locks for predicate
    /// reads, blocking and deadlock detection.
    StrictTwoPhaseLocking,
}

impl Level {
    /// Every level.
    pub const ALL: [Level; 5] = [
        Level::ReadUncommitted,
        Level::ReadCommitted,
        Level::SnapshotIsolation,
        Level::SerializableSnapshotIsolation,
        Level::StrictTwoPhaseLocking,
    ];

    /// Short label used in history headers, for example `si`.
    pub fn label(self) -> &'static str {
        match self {
            Level::ReadUncommitted => "ru",
            Level::ReadCommitted => "rc",
            Level::SnapshotIsolation => "si",
            Level::SerializableSnapshotIsolation => "ssi",
            Level::StrictTwoPhaseLocking => "s2pl",
        }
    }
}

/// Timing constants of the planted bugs, in logical clock ticks (one tick
/// per engine action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Knobs {
    /// B3: ticks between the visibility of successive rows of one commit.
    pub b3_stride: u64,
    /// B4: how far the snapshot clock lags the real clock.
    pub b4_lag: u64,
    /// P4: ticks after a write before the secondary index holds its new
    /// `attr`.
    pub p4_window: u64,
    /// P7: how far the index used by `SUM` lags the snapshot.
    pub p7_lag: u64,
}

impl Default for Knobs {
    fn default() -> Self {
        Knobs {
            b3_stride: 3,
            b4_lag: 6,
            p4_window: 6,
            p7_lag: 6,
        }
    }
}

/// Engine configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    /// Isolation level.
    pub level: Level,
    /// Planted bugs switched on.
    pub mutations: Vec<Mutation>,
    /// Number of asynchronous replicas (endpoints `replica-0` ...).
    pub replicas: u8,
    /// Seed of the scheduler used by [`crate::run`].
    pub seed: u64,
    /// Tables and indexes: `tables` and `indexed` are used; `target` is
    /// replaced by [`EngineConfig::target_label`] in emitted histories.
    pub header: Header,
    /// Per mille of commits replaced by a client-side rollback ([`crate::run`] only).
    pub abort_permille: u16,
    /// Per mille of commits whose acknowledgement is lost: the transaction
    /// commits but the history records `info` ([`crate::run`] only).
    pub info_permille: u16,
    /// Bug timing constants.
    pub knobs: Knobs,
    /// At [`Level::ReadUncommitted`] only: writes take no row locks and
    /// apply to the latest version present, committed or not (dirty
    /// writes, allowed by the read-uncommitted model, which forbids `G0`
    /// over committed transactions only). A write that would close a
    /// cycle of write-write dependencies aborts with a serialization
    /// failure, so committed transactions never form `G0`. Off by
    /// default; other levels ignore it.
    pub dirty_writes: bool,
    /// Per mille of scheduler steps ([`crate::run`] only) at which
    /// replica applies may be chosen; 1000 (the default) treats them like
    /// any other action. Lower values make replicas lag behind the
    /// primary, as a slow replication link would. A fault profile of the
    /// environment, not a mutation.
    pub replica_apply_permille: u16,
}

impl EngineConfig {
    /// Configuration with no mutations, no replicas, no injected aborts.
    pub fn new(level: Level, header: Header, seed: u64) -> Self {
        EngineConfig {
            level,
            mutations: Vec::new(),
            replicas: 0,
            seed,
            header,
            abort_permille: 0,
            info_permille: 0,
            knobs: Knobs::default(),
            dirty_writes: false,
            replica_apply_permille: 1000,
        }
    }

    /// Whether dirty writes are on: [`EngineConfig::dirty_writes`] at
    /// read-uncommitted.
    pub fn dirty_writes_active(&self) -> bool {
        self.dirty_writes && self.level == Level::ReadUncommitted
    }

    /// Target label, for example `refdb-si` or `refdb-ssi+B5+P1`.
    pub fn target_label(&self) -> String {
        let mut s = format!("refdb-{}", self.level.label());
        if self.dirty_writes_active() {
            s.push_str("-dirty");
        }
        let mut ms = self.mutations.clone();
        ms.sort_unstable();
        ms.dedup();
        for m in ms {
            s.push('+');
            s.push_str(m.code());
        }
        s
    }
}

/// Where a transaction runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Endpoint {
    /// The primary.
    #[default]
    Primary,
    /// The connection pooler, which routes to the primary.
    Pooler,
    /// Asynchronous replica `n`; read-only.
    Replica(u8),
}

impl Endpoint {
    /// Parse `primary`, `pooler` or `replica-N`.
    pub fn parse(s: &str) -> Option<Endpoint> {
        match s {
            "primary" => Some(Endpoint::Primary),
            "pooler" => Some(Endpoint::Pooler),
            _ => s
                .strip_prefix("replica-")
                .and_then(|n| n.parse().ok())
                .map(Endpoint::Replica),
        }
    }

    /// Label as written in histories.
    pub fn label(self) -> String {
        match self {
            Endpoint::Primary => "primary".into(),
            Endpoint::Pooler => "pooler".into(),
            Endpoint::Replica(n) => format!("replica-{n}"),
        }
    }
}

/// A transaction submitted by a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientTxn {
    /// Micro-operations; `out` fields are ignored and filled by the engine.
    pub mops: Vec<Mop>,
    /// Session id; `None` means the client slot's own session.
    pub session: Option<u32>,
    /// Endpoint; `None` routes to the primary and records no endpoint.
    pub endpoint: Option<Endpoint>,
}

impl ClientTxn {
    /// A primary transaction with no session hint.
    pub fn new(mops: Vec<Mop>) -> Self {
        ClientTxn {
            mops,
            session: None,
            endpoint: None,
        }
    }
}
