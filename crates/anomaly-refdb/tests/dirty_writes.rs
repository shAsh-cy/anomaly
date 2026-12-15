//! Read-uncommitted with dirty writes: exhaustive exploration and the
//! seeded scheduler both produce writes on top of another transaction's
//! uncommitted version, followed by every combination of commit and
//! rollback of the two writers, and never `G0` over committed
//! transactions.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use anomaly_history::{Family, Mop};
use anomaly_refdb::{
    EngineConfig, ExploreOptions, GroundTruth, Level, explore_with, run_with_setup,
};
use anomaly_workload::{GenParams, Generator};
use common::assert_level;
use common::programs::{ap, header, ins, r, ups};
use std::collections::BTreeSet;

/// `(base writer committed, dirty writer committed)` for every write
/// that landed on a version whose writer had not committed yet.
fn dirty_writes(gt: &GroundTruth) -> BTreeSet<(bool, bool)> {
    let mut out = BTreeSet::new();
    for v in gt.versions.values() {
        let Some(base) = v.prev.and_then(|p| gt.writer(p)) else {
            continue;
        };
        if base == v.writer {
            continue;
        }
        let b = &gt.txns[base as usize];
        let uncommitted_then = !b.committed || b.commit_ts.is_some_and(|c| c > v.created);
        if uncommitted_then {
            out.insert((b.committed, gt.committed(v.writer)));
        }
    }
    out
}

fn dirty_cfg(level: Level) -> EngineConfig {
    let mut cfg = EngineConfig::new(level, header(), 0);
    cfg.dirty_writes = true;
    cfg
}

/// Two writers on one row, then a pair writing two rows in opposite
/// orders (the write that would close a `G0` cycle must abort).
fn programs() -> Vec<(&'static str, Vec<Vec<Vec<Mop>>>)> {
    vec![
        (
            "dirty write on an insert",
            vec![
                vec![vec![ins(0, 1, 1, 0), ap(0, 1, 2)]],
                vec![vec![ap(0, 1, 3), r(0, 1)]],
            ],
        ),
        (
            "opposite write orders",
            vec![
                vec![
                    vec![ins(0, 1, 1, 0), ins(0, 2, 2, 0)],
                    vec![ap(0, 1, 3), ap(0, 2, 4)],
                ],
                vec![vec![ups(0, 2, 5, 0), ap(0, 1, 6)]],
            ],
        ),
    ]
}

#[test]
fn exploration_reaches_dirty_writes_with_every_outcome() {
    let opts = ExploreOptions {
        client_aborts: true,
    };
    let mut seen = BTreeSet::new();
    let mut guard_fired = false;
    for (name, prog) in programs() {
        let n = explore_with(&dirty_cfg(Level::ReadUncommitted), &prog, opts, |h, gt| {
            assert_level(Level::ReadUncommitted, gt, name);
            seen.extend(dirty_writes(gt));
            guard_fired |= h
                .ops
                .iter()
                .any(|o| o.error.as_deref() == Some("serialization-failure"));
            assert_eq!(h.header.target, "refdb-ru-dirty");
        });
        assert!(n > 0, "{name}");
    }
    let all: BTreeSet<_> = [(false, false), (false, true), (true, false), (true, true)].into();
    assert_eq!(seen, all);
    assert!(guard_fired, "no write was refused to prevent G0");
}

#[test]
fn without_the_option_no_dirty_write_and_no_rollback() {
    for level in [Level::ReadUncommitted, Level::ReadCommitted] {
        let cfg = EngineConfig::new(level, header(), 0);
        for (name, prog) in programs() {
            explore_with(&cfg, &prog, ExploreOptions::default(), |h, gt| {
                assert!(dirty_writes(gt).is_empty(), "{level:?} {name}");
                assert!(
                    h.ops
                        .iter()
                        .all(|o| o.error.as_deref() != Some("client-abort"))
                );
            });
        }
    }
    // Other levels ignore the option.
    let cfg = dirty_cfg(Level::ReadCommitted);
    assert!(!cfg.dirty_writes_active());
    explore_with(
        &cfg,
        &programs()[0].1,
        ExploreOptions::default(),
        |_, gt| {
            assert!(dirty_writes(gt).is_empty());
        },
    );
}

#[test]
fn client_aborts_add_executions_deterministically() {
    let cfg = dirty_cfg(Level::ReadUncommitted);
    let prog = &programs()[0].1;
    let plain = explore_with(&cfg, prog, ExploreOptions::default(), |_, _| {});
    let opts = ExploreOptions {
        client_aborts: true,
    };
    let mut a = Vec::new();
    let n = explore_with(&cfg, prog, opts, |h, _| {
        a.push(anomaly_history::io::write_history(h));
    });
    let mut b = Vec::new();
    explore_with(&cfg, prog, opts, |h, _| {
        b.push(anomaly_history::io::write_history(h));
    });
    assert!(n > plain, "{n} <= {plain}");
    assert_eq!(a, b);
}

/// The seeded scheduler with generated workloads, as the checker's
/// cross-check runs it.
#[test]
fn seeded_runs_produce_dirty_writes() {
    let mut seen = BTreeSet::new();
    for family in [Family::A, Family::C, Family::D] {
        for seed in 0..6 {
            let g = Generator::new(family, seed, GenParams::default());
            let mut cfg = EngineConfig::new(Level::ReadUncommitted, g.header(), seed);
            cfg.dirty_writes = true;
            cfg.abort_permille = 50;
            cfg.info_permille = 20;
            let setup = g.setup();
            let plans = g.map(common::client);
            let (_, gt) = run_with_setup(&cfg, setup, plans, 4, 120);
            assert_level(Level::ReadUncommitted, &gt, &format!("{family:?} {seed}"));
            seen.extend(dirty_writes(&gt));
        }
    }
    assert!(seen.contains(&(true, true)), "{seen:?}");
    assert!(seen.iter().any(|(b, t)| !b || !t), "{seen:?}");
}
