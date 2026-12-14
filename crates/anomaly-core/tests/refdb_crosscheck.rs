//! Cross-check against the reference engine: unmutated executions of each
//! isolation level must never be reported inconsistent with the model that
//! level implements. A failure here is a false positive (R2).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use anomaly_core::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::{Family, Verdict};
use anomaly_refdb::{ClientTxn, Endpoint, EngineConfig, Level, run_with_setup};
use anomaly_workload::{GenParams, Generator, TxnPlan};

fn client(p: TxnPlan) -> ClientTxn {
    ClientTxn {
        mops: p.txn,
        session: p.session_hint,
        endpoint: p.endpoint.as_deref().and_then(Endpoint::parse),
    }
}

fn history(level: Level, family: Family, seed: u64, aborts: u16, info: u16) -> History {
    let g = Generator::new(family, seed, GenParams::default());
    let mut cfg = EngineConfig::new(level, g.header(), seed);
    cfg.abort_permille = aborts;
    cfg.info_permille = info;
    let setup = g.setup();
    run_with_setup(&cfg, setup, g.map(client), 4, 120).0
}

/// The model each level must satisfy.
fn model(level: Level) -> &'static str {
    match level {
        Level::ReadUncommitted => "read-uncommitted",
        Level::ReadCommitted => "read-committed",
        Level::SnapshotIsolation => "snapshot-isolation",
        Level::SerializableSnapshotIsolation => "serializable",
        Level::StrictTwoPhaseLocking => "strict-serializable",
    }
}

fn sweep(seeds: u64) -> Vec<String> {
    let mut failures = Vec::new();
    for level in Level::ALL {
        for family in [Family::A, Family::B, Family::C, Family::D] {
            for seed in 0..seeds {
                for (aborts, info) in [(0, 0), (50, 20)] {
                    let h = history(level, family, seed, aborts, info);
                    let opts = CheckOptions {
                        models: vec![model(level).to_string()],
                        clock: None,
                        ..CheckOptions::default()
                    };
                    let rep = check(&h, &opts);
                    if rep.models[0].verdict == Verdict::Inconsistent {
                        let names: Vec<_> = rep
                            .anomalies
                            .iter()
                            .filter(|a| rep.models[0].anomalies.contains(&a.id))
                            .map(|a| a.name.clone())
                            .collect();
                        failures.push(format!(
                            "{level:?} {family:?} seed {seed} aborts {aborts} info {info}: {names:?}"
                        ));
                    }
                }
            }
        }
    }
    failures
}

#[test]
fn unmutated_levels_have_no_false_positives() {
    let failures = sweep(8);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Wider sweep for `make full`.
#[test]
#[ignore = "wide sweep; run with --ignored"]
fn unmutated_levels_wide() {
    let failures = sweep(100);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
