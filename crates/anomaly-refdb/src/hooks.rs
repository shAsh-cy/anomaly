//! Mutation hook points. Each planted bug is a bit in [`Hooks`], and each
//! method below is the single place where the engine consults it. The
//! method names are the hook points listed in `docs/PLANTED_BUGS_DESIGN.md`.

use crate::config::Knobs;
use crate::mutation::Mutation;

/// The set of active mutations and their timing constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hooks {
    bits: u16,
    knobs: Knobs,
}

fn bit(m: Mutation) -> u16 {
    let i = Mutation::ALL.iter().position(|x| *x == m).unwrap_or(0);
    1 << i
}

impl Hooks {
    pub fn new(ms: &[Mutation], knobs: Knobs) -> Self {
        let bits = ms.iter().fold(0, |b, m| b | bit(*m));
        Hooks { bits, knobs }
    }

    fn has(self, m: Mutation) -> bool {
        self.bits & bit(m) != 0
    }

    /// `snapshot_clock` (B4): the clock a snapshot is taken from.
    pub fn snapshot_clock(self, now: u64) -> u64 {
        if self.has(Mutation::B4StaleSnapshot) {
            now.saturating_sub(self.knobs.b4_lag)
        } else {
            now
        }
    }

    /// `read_dirty` (B2): plain reads see uncommitted versions.
    pub fn read_dirty(self) -> bool {
        self.has(Mutation::B2DirtyRead)
    }

    /// `commit_visibility` (B3): delay after the commit timestamp at which
    /// the `k`-th written row becomes visible.
    pub fn commit_visibility(self, k: u64) -> u64 {
        if self.has(Mutation::B3FracturedCommit) {
            k * self.knobs.b3_stride
        } else {
            0
        }
    }

    /// `first_committer_wins` (B1): whether a write that finds a committed
    /// version newer than its snapshot aborts.
    pub fn first_committer_wins(self) -> bool {
        !self.has(Mutation::B1LostUpdate)
    }

    /// `siread_item` (B5): whether SSI records item reads.
    pub fn siread_item(self) -> bool {
        !self.has(Mutation::B5SsiBlindSpot)
    }

    /// `siread_range` (P1): whether SSI records predicate reads.
    pub fn siread_range(self) -> bool {
        !self.has(Mutation::P1MissingRangeLock)
    }

    /// `abort_cleanup` (B6): whether an aborted transaction's versions stay.
    pub fn abort_leaks(self) -> bool {
        self.has(Mutation::B6AbortLeak)
    }

    /// `replica_apply` (B7): whether replicas may apply commits out of
    /// commit order (keeping the order of commits that share a row).
    pub fn replica_reorders(self) -> bool {
        self.has(Mutation::B7ReplicaLongFork)
    }

    /// `scan_visibility` (P2): whether range scans also return rows whose
    /// insert committed after the snapshot.
    pub fn scan_sees_new_rows(self) -> bool {
        self.has(Mutation::P2SnapshotLeakOnScan)
    }

    /// `index_entry` (P3): whether index-range scans return rows whose
    /// visible version is a tombstone.
    pub fn index_dead_entries(self) -> bool {
        self.has(Mutation::P3DeadIndexEntries)
    }

    /// `index_key` (P4): the clock at which the index key of a version
    /// written at `created` switches to its new `attr`.
    pub fn index_fix_at(self, created: u64) -> u64 {
        if self.has(Mutation::P4StaleSecondaryIndex) {
            created + self.knobs.p4_window
        } else {
            created
        }
    }

    /// `upsert_check` (P5): whether the upsert uniqueness check reads the
    /// statement snapshot instead of the latest version.
    pub fn upsert_checks_snapshot(self) -> bool {
        self.has(Mutation::P5UpsertRace)
    }

    /// `locking_read` (P6): whether `FOR UPDATE` degrades to a plain
    /// snapshot read that takes no new lock.
    pub fn weak_locking_read(self) -> bool {
        self.has(Mutation::P6WeakLockingRead)
    }

    /// `sum_source` (P7): lag of the index `SUM` reads, if stale.
    pub fn stale_sum_lag(self) -> Option<u64> {
        self.has(Mutation::P7AggregateDrift)
            .then_some(self.knobs.p7_lag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hook_toggles() {
        let k = Knobs::default();
        let none = Hooks::new(&[], k);
        let all = Hooks::new(&Mutation::ALL, k);
        assert_eq!(none.snapshot_clock(10), 10);
        assert_eq!(all.snapshot_clock(10), 10 - k.b4_lag);
        assert!(!none.read_dirty() && all.read_dirty());
        assert_eq!(none.commit_visibility(2), 0);
        assert_eq!(all.commit_visibility(2), 2 * k.b3_stride);
        assert!(none.first_committer_wins() && !all.first_committer_wins());
        assert!(none.siread_item() && !all.siread_item());
        assert!(none.siread_range() && !all.siread_range());
        assert!(!none.abort_leaks() && all.abort_leaks());
        assert!(!none.replica_reorders() && all.replica_reorders());
        assert!(!none.scan_sees_new_rows() && all.scan_sees_new_rows());
        assert!(!none.index_dead_entries() && all.index_dead_entries());
        assert_eq!(none.index_fix_at(4), 4);
        assert_eq!(all.index_fix_at(4), 4 + k.p4_window);
        assert!(!none.upsert_checks_snapshot() && all.upsert_checks_snapshot());
        assert!(!none.weak_locking_read() && all.weak_locking_read());
        assert_eq!(none.stale_sum_lag(), None);
        assert_eq!(all.stale_sum_lag(), Some(k.p7_lag));
    }
}
