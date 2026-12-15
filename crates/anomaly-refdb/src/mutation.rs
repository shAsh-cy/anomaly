//! Planted-bug mutation switches (BUILD section 5.2). Each switch names one
//! deliberate defect. Never change a mutation to make it detectable.

/// A planted bug.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mutation {
    /// B1 Lost update: snapshot isolation without first-committer-wins.
    B1LostUpdate,
    /// B2 Dirty read: reads see uncommitted versions.
    B2DirtyRead,
    /// B3 Fractured commit: commits become visible row by row.
    B3FracturedCommit,
    /// B4 Stale snapshot: snapshot taken from a lagging clock.
    B4StaleSnapshot,
    /// B5 SSI blind spot: rw-antidependency tracking dropped for item reads.
    B5SsiBlindSpot,
    /// B6 Abort leak: an aborted transaction's write stays visible.
    B6AbortLeak,
    /// B7 Replica long fork: replicas apply commits in different orders.
    B7ReplicaLongFork,
    /// P1 Missing range lock: SSI takes no predicate locks for range scans.
    P1MissingRangeLock,
    /// P2 Snapshot leak on scan: range scans see rows inserted after the snapshot.
    P2SnapshotLeakOnScan,
    /// P3 Dead index entries: index-range scans return deleted rows.
    P3DeadIndexEntries,
    /// P4 Stale secondary index: moving `attr` updates the index after the heap.
    P4StaleSecondaryIndex,
    /// P5 Upsert race: the uniqueness check reads the snapshot.
    P5UpsertRace,
    /// P6 Weak locking read: `FOR UPDATE` reads the snapshot and locks nothing new.
    P6WeakLockingRead,
    /// P7 Aggregate drift: `SUM` computed from a stale index.
    P7AggregateDrift,
}

impl Mutation {
    /// Every mutation, in table order.
    pub const ALL: [Mutation; 14] = [
        Mutation::B1LostUpdate,
        Mutation::B2DirtyRead,
        Mutation::B3FracturedCommit,
        Mutation::B4StaleSnapshot,
        Mutation::B5SsiBlindSpot,
        Mutation::B6AbortLeak,
        Mutation::B7ReplicaLongFork,
        Mutation::P1MissingRangeLock,
        Mutation::P2SnapshotLeakOnScan,
        Mutation::P3DeadIndexEntries,
        Mutation::P4StaleSecondaryIndex,
        Mutation::P5UpsertRace,
        Mutation::P6WeakLockingRead,
        Mutation::P7AggregateDrift,
    ];

    /// Short code, for example `B1`.
    pub fn code(self) -> &'static str {
        match self {
            Mutation::B1LostUpdate => "B1",
            Mutation::B2DirtyRead => "B2",
            Mutation::B3FracturedCommit => "B3",
            Mutation::B4StaleSnapshot => "B4",
            Mutation::B5SsiBlindSpot => "B5",
            Mutation::B6AbortLeak => "B6",
            Mutation::B7ReplicaLongFork => "B7",
            Mutation::P1MissingRangeLock => "P1",
            Mutation::P2SnapshotLeakOnScan => "P2",
            Mutation::P3DeadIndexEntries => "P3",
            Mutation::P4StaleSecondaryIndex => "P4",
            Mutation::P5UpsertRace => "P5",
            Mutation::P6WeakLockingRead => "P6",
            Mutation::P7AggregateDrift => "P7",
        }
    }

    /// Anomaly classes predicted to detect this bug (BUILD section 5.2).
    pub fn predicted(self) -> &'static [&'static str] {
        match self {
            Mutation::B1LostUpdate => &["G-single"],
            Mutation::B2DirtyRead => &["G1b", "G1a"],
            Mutation::B3FracturedCommit => &["G-single"],
            Mutation::B4StaleSnapshot => &["G-single-session", "G-single-realtime"],
            Mutation::B5SsiBlindSpot => &["G2-item"],
            Mutation::B6AbortLeak => &["G1a"],
            Mutation::B7ReplicaLongFork => &["G-nonadjacent"],
            Mutation::P1MissingRangeLock => &["G2"],
            Mutation::P2SnapshotLeakOnScan => &["internal-predicate", "G-single-predicate"],
            Mutation::P3DeadIndexEntries => &["G1a-predicate", "predicate-mismatch"],
            Mutation::P4StaleSecondaryIndex => &["predicate-mismatch", "G-single-predicate"],
            Mutation::P5UpsertRace => &["duplicate-element", "G-single"],
            Mutation::P6WeakLockingRead => &["G-single"],
            Mutation::P7AggregateDrift => &["aggregate-mismatch", "internal-predicate"],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Mutation;

    #[test]
    fn codes_unique() {
        let mut c: Vec<_> = Mutation::ALL.iter().map(|m| m.code()).collect();
        c.sort_unstable();
        c.dedup();
        assert_eq!(c.len(), 14);
        assert!(Mutation::ALL.iter().all(|m| !m.predicted().is_empty()));
    }
}
