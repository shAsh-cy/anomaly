//! Which configurations each planted bug runs in, and running the
//! reference engine for one of them.
//!
//! Levels and families follow `docs/PLANTED_BUGS_DESIGN.md`: each bug
//! runs at the level it targets (the level of its white-box
//! demonstration) on every family listed as able to expose it. Every run
//! uses the same engine settings: 6 client processes, 10% client aborts
//! (B2 and B6 need aborts), no lost acknowledgements, and 2 replicas for
//! family E. Two bugs differ, by the decisions recorded in
//! `docs/PLANTED_BUGS_DESIGN.md`: B4 is judged against strong session
//! snapshot isolation, which the engine's SI level provides and which a
//! client can check through session order, and B7 runs with slow
//! replicas (a fault profile of the replication link).

use crate::workload::Workload;
use anomaly_history::io::History;
use anomaly_refdb::{ClientTxn, Endpoint, EngineConfig, Level, Mutation, run_with_setup};

/// Client processes per run.
pub const PROCESSES: u32 = 6;
/// Client aborts per mille of commits.
pub const ABORT_PERMILLE: u16 = 100;
/// Replicas for family E.
pub const REPLICAS: u8 = 2;
/// Slow replicas (B7): per mille of scheduler steps at which replica
/// applies may run.
pub const SLOW_REPLICA_PERMILLE: u16 = 100;

/// One run configuration (without the seed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Config {
    /// Engine level.
    pub level: Level,
    /// Workload.
    pub workload: WorkloadKey,
}

/// A sortable workload key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorkloadKey(pub &'static str);

impl WorkloadKey {
    /// The workload.
    pub fn workload(self) -> Workload {
        // Labels come from the table below and always parse.
        Workload::parse(self.0).unwrap_or(Workload {
            family: anomaly_history::Family::D,
            e_base: anomaly_history::Family::A,
            profile: anomaly_workload::Profile::Random,
        })
    }
}

/// The level each bug targets and the families that can expose it. The
/// skew profiles (`a-skew`, `c-skew`) join every bug that their shape
/// (predicate reads, aggregates, inserts and moves; no item reads,
/// appends, upserts or locking reads) can expose.
pub fn targets(m: Mutation) -> (Level, &'static [&'static str]) {
    use Level::{
        ReadCommitted as Rc, SerializableSnapshotIsolation as Ssi, SnapshotIsolation as Si,
    };
    match m {
        Mutation::B1LostUpdate => (Si, &["a", "c", "d", "e-a", "a-skew", "c-skew"]),
        Mutation::B2DirtyRead | Mutation::B6AbortLeak => {
            (Rc, &["a", "b", "c", "d", "e-a", "a-skew", "c-skew"])
        }
        Mutation::B3FracturedCommit | Mutation::B4StaleSnapshot => {
            (Si, &["a", "b", "c", "d", "e-a", "a-skew", "c-skew"])
        }
        Mutation::B5SsiBlindSpot => (Ssi, &["a", "c", "d", "e-a"]),
        Mutation::B7ReplicaLongFork => (Si, &["e-a", "e-d"]),
        Mutation::P1MissingRangeLock => (Ssi, &["a", "b", "c", "e-a", "a-skew", "c-skew"]),
        Mutation::P2SnapshotLeakOnScan => (Si, &["a", "c", "e-a", "a-skew", "c-skew"]),
        Mutation::P3DeadIndexEntries => (Si, &["b"]),
        Mutation::P4StaleSecondaryIndex => (Si, &["a", "b", "c", "e-a", "a-skew", "c-skew"]),
        Mutation::P5UpsertRace => (Rc, &["a", "c", "e-a"]),
        Mutation::P6WeakLockingRead => (Rc, &["a", "e-a"]),
        Mutation::P7AggregateDrift => (Si, &["a", "e-a", "a-skew"]),
    }
}

/// A planted configuration: the engine configuration, the model the
/// histories are judged against, and the replication fault profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Plan {
    /// Level and workload.
    pub cfg: Config,
    /// Model the histories are judged against.
    pub model: &'static str,
    /// Replicas apply at [`SLOW_REPLICA_PERMILLE`] of the steps.
    pub slow_replicas: bool,
}

impl Plan {
    /// The default plan of a configuration: its level's claimed model,
    /// replicas at full speed.
    pub fn claimed(cfg: Config) -> Plan {
        Plan {
            cfg,
            model: claimed_model(cfg.level),
            slow_replicas: false,
        }
    }

    /// The plan bug `m` runs on configuration `cfg` with (its control
    /// uses the same plan). B4 is judged against strong session snapshot
    /// isolation only without replicas: replica reads lag the session's
    /// own commits by design, so family E does not provide it.
    pub fn for_bug(m: Mutation, cfg: Config) -> Plan {
        let mut p = Plan::claimed(cfg);
        let replicated = cfg.workload.workload().family == anomaly_history::Family::E;
        match m {
            Mutation::B4StaleSnapshot if !replicated => {
                p.model = "strong-session-snapshot-isolation";
            }
            Mutation::B7ReplicaLongFork => p.slow_replicas = true,
            _ => {}
        }
        p
    }
}

/// The model bug `m` is judged against (on families without replicas).
pub fn model_for(m: Mutation) -> &'static str {
    let (level, _) = targets(m);
    Plan::for_bug(
        m,
        Config {
            level,
            workload: WorkloadKey("a"),
        },
    )
    .model
}

/// The consistency model an engine level claims.
pub fn claimed_model(l: Level) -> &'static str {
    match l {
        Level::ReadUncommitted => "read-uncommitted",
        Level::ReadCommitted => "read-committed",
        Level::SnapshotIsolation => "snapshot-isolation",
        Level::SerializableSnapshotIsolation => "serializable",
        Level::StrictTwoPhaseLocking => "strict-serializable",
    }
}

/// Run the reference engine: `budget` transactions of `cfg` with `seed`,
/// with `mutation` switched on if given.
pub fn run(cfg: Config, mutation: Option<Mutation>, seed: u64, budget: u64) -> History {
    run_plan(Plan::claimed(cfg), mutation, seed, budget)
}

/// [`run`] with a plan's engine settings.
pub fn run_plan(plan: Plan, mutation: Option<Mutation>, seed: u64, budget: u64) -> History {
    let cfg = plan.cfg;
    let w = cfg.workload.workload();
    let g = w.generator(seed);
    let mut ec = EngineConfig::new(cfg.level, g.header(), seed);
    ec.mutations = mutation.into_iter().collect();
    ec.abort_permille = ABORT_PERMILLE;
    if w.family == anomaly_history::Family::E {
        ec.replicas = REPLICAS;
    }
    if plan.slow_replicas {
        ec.replica_apply_permille = SLOW_REPLICA_PERMILLE;
    }
    let setup = g.setup();
    let plans = g.map(|p| ClientTxn {
        mops: p.txn,
        session: p.session_hint,
        endpoint: p.endpoint.as_deref().and_then(Endpoint::parse),
    });
    run_with_setup(&ec, setup, plans, PROCESSES, budget).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bug_has_targets_and_runs_are_deterministic() {
        for m in Mutation::ALL {
            let (l, fams) = targets(m);
            assert_ne!(fams.len(), 0);
            assert_ne!(claimed_model(l), "");
        }
        assert_eq!(
            claimed_model(Level::StrictTwoPhaseLocking),
            "strict-serializable"
        );
        assert_eq!(claimed_model(Level::ReadUncommitted), "read-uncommitted");
        let c = Config {
            level: Level::SnapshotIsolation,
            workload: WorkloadKey("e-d"),
        };
        let a = run(c, Some(Mutation::B7ReplicaLongFork), 1, 20);
        let b = run(c, Some(Mutation::B7ReplicaLongFork), 1, 20);
        assert_eq!(a.ops, b.ops);
        assert!(a.header.target.contains("B7"));
        let slow = Plan::for_bug(Mutation::B7ReplicaLongFork, c);
        assert!(slow.slow_replicas);
        assert_eq!(slow.model, "snapshot-isolation");
        let s1 = run_plan(slow, Some(Mutation::B7ReplicaLongFork), 1, 20);
        assert_eq!(
            s1.ops,
            run_plan(slow, Some(Mutation::B7ReplicaLongFork), 1, 20).ops
        );
        assert_ne!(s1.ops, a.ops);
        assert_eq!(
            model_for(Mutation::B4StaleSnapshot),
            "strong-session-snapshot-isolation"
        );
        assert_eq!(model_for(Mutation::P6WeakLockingRead), "read-committed");
        let replicated = Config {
            level: Level::SnapshotIsolation,
            workload: WorkloadKey("e-a"),
        };
        assert_eq!(
            Plan::for_bug(Mutation::B4StaleSnapshot, replicated).model,
            "snapshot-isolation"
        );
        let skew = Config {
            level: Level::SnapshotIsolation,
            workload: WorkloadKey("c-skew"),
        };
        let h = run(skew, None, 3, 30);
        assert_eq!(h.header.profile.as_deref(), Some("skew"));
        for m in Mutation::ALL {
            for f in targets(m).1 {
                assert!(Workload::parse(f).is_ok(), "{f}");
            }
        }
    }
}
