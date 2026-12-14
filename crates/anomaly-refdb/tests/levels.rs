//! Without mutations, every level's ground truth satisfies the level.

mod common;

use anomaly_history::Family;
use anomaly_refdb::Level;
use common::{Graph, Spec, any_rw, assert_level, data};

fn sweep(level: Level, family: Family, seeds: u64) {
    for seed in 0..seeds {
        let mut s = Spec::new(level, family);
        s.abort_permille = 50;
        s.info_permille = 20;
        let (h, gt) = s.run(seed);
        assert!(
            h.ops.len() >= 2 * 120,
            "every started transaction completes"
        );
        assert_level(level, &gt, &format!("{level:?} {family:?} seed {seed}"));
    }
}

#[test]
fn read_uncommitted() {
    for f in [Family::A, Family::D] {
        sweep(Level::ReadUncommitted, f, 20);
    }
}

#[test]
fn read_committed() {
    for f in [Family::A, Family::B, Family::C, Family::D] {
        sweep(Level::ReadCommitted, f, 20);
    }
}

#[test]
fn snapshot_isolation() {
    for f in [Family::A, Family::B, Family::C, Family::D] {
        sweep(Level::SnapshotIsolation, f, 25);
    }
}

#[test]
fn serializable_snapshot_isolation() {
    for f in [Family::A, Family::B, Family::C, Family::D] {
        sweep(Level::SerializableSnapshotIsolation, f, 25);
    }
}

#[test]
fn strict_two_phase_locking() {
    for f in [Family::A, Family::B, Family::C, Family::D] {
        sweep(Level::StrictTwoPhaseLocking, f, 25);
    }
}

#[test]
fn snapshot_isolation_with_replicas() {
    // Replica reads see a prefix of commit order: still snapshot isolation,
    // but not real-time ordered.
    for seed in 0..20 {
        let mut s = Spec::new(Level::SnapshotIsolation, Family::E);
        s.replicas = 2;
        let (_, gt) = s.run(seed);
        let g = Graph::build(&gt, false);
        assert!(!g.cyclic(&data), "seed {seed}");
        assert_eq!(g.single_rw(&any_rw, &data), None, "seed {seed}");
        assert_eq!(gt.replica_orders.len(), 2);
    }
}

#[test]
fn deadlocks_resolve_under_two_phase_locking() {
    let mut deadlocks = 0;
    for seed in 0..10 {
        let mut s = Spec::new(Level::StrictTwoPhaseLocking, Family::D);
        s.processes = 6;
        let (h, _) = s.run(seed);
        deadlocks += h
            .ops
            .iter()
            .filter(|o| o.error.as_deref() == Some("deadlock"))
            .count();
    }
    assert!(deadlocks > 0);
}
