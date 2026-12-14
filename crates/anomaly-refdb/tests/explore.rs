//! Exhaustive exploration: every execution of small programs satisfies
//! its level, and exploration is deterministic.

mod common;

use anomaly_history::io::write_history;
use anomaly_refdb::{EngineConfig, Level, explore};
use common::assert_level;
use common::programs::{header, programs};

#[test]
fn every_execution_satisfies_its_level() {
    for level in Level::ALL {
        let cfg = EngineConfig::new(level, header(), 0);
        for (name, prog) in programs() {
            let n = explore(&cfg, &prog, |_, gt| {
                assert_level(level, gt, &format!("{level:?} {name}"));
            });
            assert!(n > 0, "{level:?} {name}: {n} executions");
        }
    }
}

#[test]
fn exploration_is_deterministic() {
    let cfg = EngineConfig::new(Level::SerializableSnapshotIsolation, header(), 0);
    let prog = &programs()[0].1;
    let mut first = Vec::new();
    let a = explore(&cfg, prog, |h, _| first.push(write_history(h)));
    let mut second = Vec::new();
    let b = explore(&cfg, prog, |h, _| second.push(write_history(h)));
    assert_eq!(a, b);
    assert_eq!(first, second);
    // Histories record only invoke and completion times, so different
    // interleavings of inner micro-operations can give equal histories;
    // there must still be many distinct ones.
    let mut sorted = first.clone();
    sorted.sort();
    sorted.dedup();
    assert!(
        sorted.len() > 100,
        "{} distinct of {}",
        sorted.len(),
        first.len()
    );
}

#[test]
fn two_phase_locking_explores_deadlock_victims() {
    let cfg = EngineConfig::new(Level::StrictTwoPhaseLocking, header(), 0);
    let prog = &programs()[0].1;
    let mut victims = 0u64;
    explore(&cfg, prog, |h, _| {
        victims += h
            .ops
            .iter()
            .filter(|o| o.error.as_deref() == Some("deadlock"))
            .count() as u64;
    });
    assert!(victims > 0);
}
