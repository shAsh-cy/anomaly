//! `anomaly experiment`: `c2` (the predicate headline on local
//! PostgreSQL, in [`c2`]) and `local` (embedded and in-process targets),
//! and the judging both share: each history checked by Anomaly and by
//! adya and Elle on its item projection, against the model the level
//! claims and against serializability.

mod c2;

pub use c2::{C2Args, c2};

use crate::oracles::{Adya, ELLE_ABSENT, Elle, ExtVerdict};
use crate::run_cmd::{self, RunArgs};
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::{Report, Verdict};
use anomaly_target::Isolation;
use anyhow::Result;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The model each PostgreSQL level claims (REPEATABLE READ is snapshot
/// isolation in PostgreSQL's documentation).
pub fn claimed(l: Isolation) -> &'static str {
    match l {
        Isolation::ReadUncommitted | Isolation::ReadCommitted => "read-committed",
        Isolation::RepeatableRead | Isolation::Snapshot => "snapshot-isolation",
        Isolation::Serializable => "serializable",
    }
}

const SER: &str = "serializable";

fn violates(r: &Report, model: &str) -> (bool, Vec<String>) {
    let Some(m) = r.models.iter().find(|m| m.model == model) else {
        return (false, Vec::new());
    };
    let mut names: Vec<String> = r
        .anomalies
        .iter()
        .filter(|a| m.anomalies.contains(&a.id))
        .map(|a| a.name.clone())
        .collect();
    names.sort();
    names.dedup();
    (m.verdict == Verdict::Inconsistent, names)
}

/// Names of every reported anomaly, sorted.
pub fn all_classes(r: &Report) -> Vec<String> {
    let mut v: Vec<String> = r.anomalies.iter().map(|a| a.name.clone()).collect();
    v.sort();
    v.dedup();
    v
}

fn ext(v: &ExtVerdict) -> Value {
    json!({"status": v.status.label(), "anomalies": v.anomalies, "note": v.note})
}

/// Every class an external checker reported over its verdicts, sorted.
fn fired(verdicts: &[&Value]) -> Vec<String> {
    let mut v: Vec<String> = verdicts
        .iter()
        .flat_map(|x| x["anomalies"].as_array().into_iter().flatten())
        .filter_map(|c| c.as_str().map(String::from))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Check one history: per checker, the claimed model and serializability.
pub fn judge(h: &History, level: Isolation, adya: Option<&Adya>, elle: Option<&Elle>) -> Value {
    let r = check(h, &CheckOptions::default());
    let model = claimed(level);
    let (c_bad, c_classes) = violates(&r, model);
    let (s_bad, s_classes) = violates(&r, SER);
    let run_ext = |m: &str| -> (Value, Value) {
        let a = adya.map_or_else(
            || ExtVerdict::not_run("adya not installed"),
            |a| a.check(h, m),
        );
        let e = elle.map_or_else(|| ExtVerdict::not_run(ELLE_ABSENT), |e| e.check(h, m));
        (ext(&a), ext(&e))
    };
    let (a_claim, e_claim) = run_ext(model);
    let (a_ser, e_ser) = run_ext(SER);
    let classes = json!({"anomaly": all_classes(&r), "adya": fired(&[&a_claim, &a_ser]),
                         "elle": fired(&[&e_claim, &e_ser])});
    json!({
        "ops": h.ops.len(), "txns": r.counts.txns,
        "claimed_model": model,
        "classes": classes,
        "anomaly": {"claimed_violated": c_bad, "claimed_classes": c_classes,
                    "serializable_violated": s_bad, "serializable_classes": s_classes,
                    "predicate_edges": r.counts.predicate_edges,
                    "all_classes": all_classes(&r)},
        "adya": {"claimed": a_claim, "serializable": a_ser},
        "elle": {"claimed": e_claim, "serializable": e_ser},
    })
}

/// Short label of a level in file names and results.
pub fn label(l: Isolation) -> &'static str {
    match l {
        Isolation::ReadUncommitted => "ru",
        Isolation::ReadCommitted => "rc",
        Isolation::RepeatableRead => "rr",
        Isolation::Snapshot => "si",
        Isolation::Serializable => "ser",
    }
}

/// Options of `anomaly experiment local`.
#[derive(Debug, Clone)]
pub struct LocalArgs {
    /// Targets.
    pub targets: Vec<String>,
    /// Workloads.
    pub workloads: Vec<String>,
    /// Seeds per configuration.
    pub seeds: u64,
    /// Wall time per run.
    pub duration: Duration,
    /// Transaction cap per run.
    pub max_txns: u64,
    /// Output directory.
    pub out: PathBuf,
    /// The command line.
    pub command: String,
}

/// `anomaly experiment local`: embedded and in-process local targets at
/// their default (strongest) level, for the matrix.
pub async fn local(a: &LocalArgs, root: &Path) -> Result<i32> {
    let scratch = a.out.join(".scratch");
    let adya = Adya::find(&scratch);
    let mut runs = Vec::new();
    for t in &a.targets {
        run_cmd::init(t, root).await?;
        for w in &a.workloads {
            for seed in 0..a.seeds {
                let run_args = RunArgs {
                    target: t.clone(),
                    workload: w.clone(),
                    profile: anomaly_workload::Profile::Random,
                    seed,
                    duration: a.duration,
                    faults: run_cmd::parse_faults("none")?,
                    level: None,
                    processes: 4,
                    max_txns: Some(a.max_txns),
                    keep_tables: false,
                    unindexed: false,
                    runs_dir: root.join("runs"),
                    budget_dir: anomaly_runner::ledger::user_budget_dir()?,
                };
                let (s, _) = run_cmd::execute(run_args, root).await?;
                let h = crate::convert_cmd::load(&s.history)?;
                let suffix = h.header.target.rsplit('-').next().unwrap_or("ser");
                let level = run_cmd::parse_level(suffix)?;
                let mut v = judge(&h, level, adya.as_ref(), None);
                v["run"] =
                    json!({"target": t, "label": h.header.target, "workload": w, "seed": seed});
                println!("{t} {w} seed {seed}: {}", summary(&v));
                runs.push(v);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&a.out)?;
    let out = json!({"generated_by": a.command, "runs": runs});
    std::fs::write(
        a.out.join("results.json"),
        serde_json::to_string_pretty(&out)? + "\n",
    )?;
    Ok(0)
}

fn summary(v: &Value) -> String {
    format!(
        "txns {}, anomaly claimed {} ser {} {:?}, adya claimed {} ser {}",
        v["txns"],
        v["anomaly"]["claimed_violated"],
        v["anomaly"]["serializable_violated"],
        v["anomaly"]["serializable_classes"],
        v["adya"]["claimed"]["status"],
        v["adya"]["serializable"]["status"]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plant::config::{Config, WorkloadKey, run};
    use anomaly_refdb::{Level, Mutation};

    #[test]
    fn judges_an_engine_history() {
        let h = run(
            Config {
                level: Level::SerializableSnapshotIsolation,
                workload: WorkloadKey("a"),
            },
            Some(Mutation::P1MissingRangeLock),
            11,
            120,
        );
        let v = judge(&h, Isolation::Serializable, None, None);
        assert_eq!(v["claimed_model"], "serializable");
        assert_eq!(v["adya"]["serializable"]["status"], "not-run");
        assert_eq!(v["classes"]["adya"], json!([]));
        assert!(v["classes"]["anomaly"].is_array());
        assert_ne!(summary(&v), "");
        assert_eq!(claimed(Isolation::RepeatableRead), "snapshot-isolation");
        assert_eq!(claimed(Isolation::ReadCommitted), "read-committed");
        assert_eq!(label(Isolation::Snapshot), "si");
        let a = json!({"anomalies": ["G2", "G0"]});
        let b = json!({"anomalies": ["G2"]});
        assert_eq!(fired(&[&a, &b]), ["G0", "G2"]);
    }
}
