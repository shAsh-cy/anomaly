//! `anomaly experiment c2`: the predicate headline on local PostgreSQL.
//! Families A and C at READ COMMITTED, REPEATABLE READ and SERIALIZABLE,
//! with and without the `attr` index, each history checked by Anomaly and
//! by adya and Elle on its item projection, against the model the level
//! claims and against serializability.

use crate::oracles::{Adya, ELLE_ABSENT, Elle, ExtStatus, ExtVerdict};
use crate::run_cmd::{self, RunArgs};
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::{Report, Verdict};
use anomaly_target::Isolation;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Options.
#[derive(Debug, Clone)]
pub struct C2Args {
    /// Seeds per configuration.
    pub seeds: u64,
    /// Wall time per run.
    pub duration: Duration,
    /// Transaction cap per run.
    pub max_txns: u64,
    /// Client processes.
    pub processes: u32,
    /// Output directory.
    pub out: PathBuf,
    /// The command line, for the file header.
    pub command: String,
}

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
    json!({
        "ops": h.ops.len(), "txns": r.counts.txns,
        "claimed_model": model,
        "anomaly": {"claimed_violated": c_bad, "claimed_classes": c_classes,
                    "serializable_violated": s_bad, "serializable_classes": s_classes,
                    "predicate_edges": r.counts.predicate_edges,
                    "all_classes": all_classes(&r)},
        "adya": {"claimed": a_claim, "serializable": a_ser},
        "elle": {"claimed": e_claim, "serializable": e_ser},
    })
}

/// The headline: Anomaly rules out serializability while adya, given the
/// item projection, accepts it.
pub fn headline(v: &Value) -> bool {
    v["anomaly"]["serializable_violated"] == true
        && v["adya"]["serializable"]["status"] == ExtStatus::Valid.label()
}

fn label(l: Isolation) -> &'static str {
    match l {
        Isolation::ReadUncommitted => "ru",
        Isolation::ReadCommitted => "rc",
        Isolation::RepeatableRead => "rr",
        Isolation::Snapshot => "si",
        Isolation::Serializable => "ser",
    }
}

#[derive(Default)]
struct Agg {
    runs: u64,
    counts: BTreeMap<String, u64>,
    classes: BTreeMap<String, u64>,
}

impl Agg {
    fn add(&mut self, v: &Value) {
        self.runs += 1;
        let mut bump = |k: &str, on: bool| {
            *self.counts.entry(k.to_string()).or_default() += u64::from(on);
        };
        bump("anomaly_claimed", v["anomaly"]["claimed_violated"] == true);
        bump(
            "anomaly_serializable",
            v["anomaly"]["serializable_violated"] == true,
        );
        for (k, who) in [("adya", "adya"), ("elle", "elle")] {
            for (m, key) in [("claimed", "claimed"), ("serializable", "serializable")] {
                bump(&format!("{k}_{m}"), v[who][key]["status"] == "invalid");
                bump(
                    &format!("{k}_{m}_not_run"),
                    v[who][key]["status"] == "not-run",
                );
            }
        }
        bump("headline", headline(v));
        for c in v["anomaly"]["serializable_classes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(s) = c.as_str() {
                *self.classes.entry(s.to_string()).or_default() += 1;
            }
        }
    }
}

/// `anomaly experiment c2`.
pub async fn c2(a: &C2Args, root: &Path) -> Result<i32> {
    run_cmd::init("postgres", root).await?;
    let scratch = a.out.join(".scratch");
    let adya = Adya::find(&scratch);
    let elle = Elle::find(&scratch);
    let hist_dir = a.out.join("histories");
    std::fs::create_dir_all(&hist_dir)
        .with_context(|| format!("creating {}", hist_dir.display()))?;
    // Histories kept by an earlier run would otherwise outlive the runs
    // that kept them: only this run's headline histories stay.
    for e in std::fs::read_dir(&hist_dir)? {
        let p = e?.path();
        if p.extension().is_some_and(|x| x == "jsonl") {
            std::fs::remove_file(&p).with_context(|| format!("removing {}", p.display()))?;
        }
    }
    let mut runs = Vec::new();
    let mut aggs: BTreeMap<(String, String, String), Agg> = BTreeMap::new();
    let levels = [
        Isolation::ReadCommitted,
        Isolation::RepeatableRead,
        Isolation::Serializable,
    ];
    for fam in ["a", "c"] {
        for level in levels {
            for unindexed in [false, true] {
                for seed in 0..a.seeds {
                    let run_args = RunArgs {
                        target: "postgres".into(),
                        workload: fam.into(),
                        seed,
                        duration: a.duration,
                        faults: run_cmd::parse_faults("none")?,
                        level: Some(level),
                        processes: a.processes,
                        max_txns: Some(a.max_txns),
                        keep_tables: false,
                        unindexed,
                        runs_dir: root.join("runs"),
                        budget_dir: anomaly_runner::ledger::user_budget_dir()?,
                    };
                    let (s, _) = run_cmd::execute(run_args, root).await?;
                    let h = crate::convert_cmd::load(&s.history)?;
                    let mut v = judge(&h, level, adya.as_ref(), elle.as_ref());
                    let variant = if unindexed { "unindexed" } else { "indexed" };
                    let name = format!("pg-{}-{fam}-{variant}-seed{seed}.jsonl", label(level));
                    let interesting = headline(&v)
                        || v["anomaly"]["claimed_violated"] == true
                        || v["adya"]["claimed"]["status"] == "invalid";
                    if interesting {
                        std::fs::copy(&s.history, hist_dir.join(&name))?;
                        v["history"] = json!(format!("histories/{name}"));
                    }
                    v["run"] = json!({"family": fam, "level": label(level), "variant": variant,
                                      "seed": seed, "stop": s.stop_reason});
                    println!(
                        "{fam} {} {variant} seed {seed}: {}",
                        label(level),
                        summary(&v)
                    );
                    aggs.entry((fam.into(), label(level).into(), variant.into()))
                        .or_default()
                        .add(&v);
                    runs.push(v);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let table: Vec<Value> = aggs
        .iter()
        .map(|((f, l, x), g)| {
            json!({"family": f, "level": l, "variant": x, "runs": g.runs,
                                     "counts": g.counts, "serializable_classes": g.classes})
        })
        .collect();
    let out = json!({
        "generated_by": a.command,
        "target": "local PostgreSQL (ANOMALY_PG_BIN)",
        "params": {"seeds": a.seeds, "duration_seconds": a.duration.as_secs(),
                   "max_txns": a.max_txns, "processes": a.processes},
        "adya": adya.as_ref().map_or_else(|| "not installed".into(), Adya::version),
        "elle": if elle.is_some() { "elle-cli (ANOMALY_ELLE_JAR)" } else { ELLE_ABSENT },
        "table": table,
        "runs": runs,
    });
    std::fs::write(
        a.out.join("results.json"),
        serde_json::to_string_pretty(&out)? + "\n",
    )?;
    Ok(0)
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
        assert!(!headline(&v));
        let mut g = Agg::default();
        g.add(&v);
        assert_eq!(g.runs, 1);
        assert_ne!(summary(&v), "");
        assert_eq!(claimed(Isolation::RepeatableRead), "snapshot-isolation");
        assert_eq!(claimed(Isolation::ReadCommitted), "read-committed");
        assert_eq!(label(Isolation::Snapshot), "si");
    }
}
