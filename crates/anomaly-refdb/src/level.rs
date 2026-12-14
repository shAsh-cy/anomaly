//! Per-level behaviour, one [`IsolationImpl`] per [`Level`]. The engine
//! asks the policy at each decision point instead of matching on levels.

use crate::config::Level;

/// When a transaction's read view is fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// At the first statement, for the whole transaction.
    Txn,
    /// At every statement.
    Statement,
}

/// Which versions a plain read sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadKind {
    /// A timestamped snapshot of committed versions.
    Snapshot,
    /// The latest version of every row, committed or not.
    Dirty,
    /// The latest committed version, protected by shared locks.
    Current,
}

/// What a write is applied to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteRule {
    /// The snapshot's version; a newer committed version aborts the writer
    /// (first-committer-wins).
    FirstCommitterWins,
    /// The latest committed version, after waiting for the row lock.
    LatestCommitted,
}

/// What a `lock: true` read does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LockingRead {
    /// Lock the rows and return their latest committed versions
    /// (PostgreSQL READ COMMITTED).
    Latest,
    /// Lock the rows; a committed version newer than the snapshot aborts
    /// with a serialization failure (PostgreSQL REPEATABLE READ).
    SnapshotChecked,
}

/// The behaviour of one isolation level at the engine's decision points.
pub(crate) trait IsolationImpl {
    /// When the read view is fixed.
    fn scope(&self) -> Scope;
    /// Which versions plain reads see.
    fn reads(&self) -> ReadKind;
    /// What writes apply to.
    fn writes(&self) -> WriteRule;
    /// What locking reads do.
    fn locking_read(&self) -> LockingRead;
    /// Plain reads take shared row and range locks (two-phase locking).
    fn shared_locks(&self) -> bool {
        false
    }
    /// Reads leave SIREAD markers and rw-antidependencies are tracked.
    fn tracks_rw(&self) -> bool {
        false
    }
}

struct ReadUncommitted;
struct ReadCommitted;
struct SnapshotIsolation;
struct Ssi;
struct TwoPhase;

impl IsolationImpl for ReadUncommitted {
    fn scope(&self) -> Scope {
        Scope::Statement
    }
    fn reads(&self) -> ReadKind {
        ReadKind::Dirty
    }
    fn writes(&self) -> WriteRule {
        WriteRule::LatestCommitted
    }
    fn locking_read(&self) -> LockingRead {
        LockingRead::Latest
    }
}

impl IsolationImpl for ReadCommitted {
    fn scope(&self) -> Scope {
        Scope::Statement
    }
    fn reads(&self) -> ReadKind {
        ReadKind::Snapshot
    }
    fn writes(&self) -> WriteRule {
        WriteRule::LatestCommitted
    }
    fn locking_read(&self) -> LockingRead {
        LockingRead::Latest
    }
}

impl IsolationImpl for SnapshotIsolation {
    fn scope(&self) -> Scope {
        Scope::Txn
    }
    fn reads(&self) -> ReadKind {
        ReadKind::Snapshot
    }
    fn writes(&self) -> WriteRule {
        WriteRule::FirstCommitterWins
    }
    fn locking_read(&self) -> LockingRead {
        LockingRead::SnapshotChecked
    }
}

impl IsolationImpl for Ssi {
    fn scope(&self) -> Scope {
        Scope::Txn
    }
    fn reads(&self) -> ReadKind {
        ReadKind::Snapshot
    }
    fn writes(&self) -> WriteRule {
        WriteRule::FirstCommitterWins
    }
    fn locking_read(&self) -> LockingRead {
        LockingRead::SnapshotChecked
    }
    fn tracks_rw(&self) -> bool {
        true
    }
}

impl IsolationImpl for TwoPhase {
    fn scope(&self) -> Scope {
        Scope::Txn
    }
    fn reads(&self) -> ReadKind {
        ReadKind::Current
    }
    fn writes(&self) -> WriteRule {
        WriteRule::LatestCommitted
    }
    fn locking_read(&self) -> LockingRead {
        LockingRead::Latest
    }
    fn shared_locks(&self) -> bool {
        true
    }
}

/// The policy object for a level.
pub(crate) fn policy(level: Level) -> &'static dyn IsolationImpl {
    match level {
        Level::ReadUncommitted => &ReadUncommitted,
        Level::ReadCommitted => &ReadCommitted,
        Level::SnapshotIsolation => &SnapshotIsolation,
        Level::SerializableSnapshotIsolation => &Ssi,
        Level::StrictTwoPhaseLocking => &TwoPhase,
    }
}
