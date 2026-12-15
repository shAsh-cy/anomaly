//! `anomaly plant`: the planted-bug table. For each mutation, each family
//! that can expose it and each seed, the reference engine runs a fixed
//! transaction budget at the level the mutation targets; every history is
//! checked by Anomaly, adya and Elle (item projection) against the model
//! the level claims. The same configurations without the mutation are the
//! controls: any detection there is a false positive.

pub mod config;
pub mod outcome;
pub mod summary;

use crate::oracles::{Adya, ELLE_ABSENT, Elle, ExtStatus};
use anomaly_history::io::{History, write_history};
use anomaly_refdb::Mutation;
use anyhow::{Context, Result};
use config::{Config, Plan, WorkloadKey, model_for, targets};
use outcome::{Checkers, Outcome, check_all};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use summary::Triple;

/// Options of `anomaly plant`.
#[derive(Debug, Clone)]
pub struct PlantArgs {
    /// Seeds per configuration (0..K).
    pub seeds: u64,
    /// Transactions per run.
    pub budget: u64,
    /// Output directory.
    pub out: PathBuf,
    /// Worker threads.
    pub jobs: usize,
    /// Print JSON instead of the text table.
    pub json: bool,
    /// Only these bug codes (empty: all).
    pub only: Vec<String>,
}

/// One unit of work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Job {
    bug: Option<Mutation>,
    cfg: Plan,
    seed: u64,
}

fn jobs(a: &PlantArgs) -> Vec<Job> {
    let mut out = Vec::new();
    let mut controls = std::collections::BTreeSet::new();
    for m in Mutation::ALL {
        if !a.only.is_empty() && !a.only.iter().any(|c| c == m.code()) {
            continue;
        }
        let (level, fams) = targets(m);
        for f in fams {
            let cfg = Plan::for_bug(
                m,
                Config {
                    level,
                    workload: WorkloadKey(f),
                },
            );
            controls.insert(cfg);
            for seed in 0..a.seeds {
                out.push(Job {
                    bug: Some(m),
                    cfg,
                    seed,
                });
            }
        }
    }
    for cfg in controls {
        for seed in 0..a.seeds {
            out.push(Job {
                bug: None,
                cfg,
                seed,
            });
        }
    }
    out
}

/// Run every job on `threads` workers; results in job order.
fn execute(all: &[Job], budget: u64, ck: &Checkers, threads: usize) -> Vec<Outcome> {
    let next = Mutex::new(0usize);
    let results: Mutex<Vec<Option<Outcome>>> = Mutex::new(vec![None; all.len()]);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                loop {
                    let i = {
                        let Ok(mut n) = next.lock() else { return };
                        let i = *n;
                        *n += 1;
                        i
                    };
                    let Some(j) = all.get(i) else { return };
                    let h = config::run_plan(j.cfg, j.bug, j.seed, budget);
                    let o = check_all(&h, j.cfg.model, ck);
                    if let Ok(mut r) = results.lock() {
                        r[i] = Some(o);
                    }
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .collect()
}

/// One-line description of a bug.
pub fn describe(m: Mutation) -> &'static str {
    match m {
        Mutation::B1LostUpdate => "Lost update: snapshot isolation without first-committer-wins",
        Mutation::B2DirtyRead => "Dirty read: reads see uncommitted versions",
        Mutation::B3FracturedCommit => "Fractured commit: commits become visible row by row",
        Mutation::B4StaleSnapshot => "Stale snapshot: snapshots from a lagging clock",
        Mutation::B5SsiBlindSpot => "SSI blind spot: no rw-antidependency from item reads",
        Mutation::B6AbortLeak => "Abort leak: an aborted transaction's writes stay visible",
        Mutation::B7ReplicaLongFork => {
            "Replica long fork: replicas apply commits in different orders"
        }
        Mutation::P1MissingRangeLock => "Missing range lock: SSI takes no predicate locks",
        Mutation::P2SnapshotLeakOnScan => "Snapshot leak on scan: scans see rows inserted later",
        Mutation::P3DeadIndexEntries => "Dead index entries: index scans return deleted rows",
        Mutation::P4StaleSecondaryIndex => "Stale secondary index: index updated after the heap",
        Mutation::P5UpsertRace => "Upsert race: the uniqueness check reads the snapshot",
        Mutation::P6WeakLockingRead => "Weak locking read: FOR UPDATE reads the snapshot, no lock",
        Mutation::P7AggregateDrift => "Aggregate drift: SUM computed from a stale index",
    }
}

/// Host load averages from `/proc/loadavg`.
pub fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg").map_or_else(
        |_| "unknown".into(),
        |s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "),
    )
}

struct Collected {
    bugs: BTreeMap<Mutation, (Triple, BTreeMap<&'static str, Triple>)>,
    controls: BTreeMap<Plan, (Triple, Vec<Value>)>,
    first: BTreeMap<Mutation, Job>,
    false_positive_jobs: Vec<Job>,
    /// Mutated runs where adya detects the bug and Anomaly does not, and
    /// per bug and family with none kept yet, the first where only
    /// Anomaly does.
    disagreement_jobs: Vec<Job>,
    runs: Vec<Value>,
    timings: Vec<Value>,
}

fn collect(all: &[Job], outs: &[Outcome]) -> Collected {
    let mut c = Collected {
        bugs: BTreeMap::new(),
        controls: BTreeMap::new(),
        first: BTreeMap::new(),
        false_positive_jobs: Vec::new(),
        disagreement_jobs: Vec::new(),
        runs: Vec::new(),
        timings: Vec::new(),
    };
    for (j, o) in all.iter().zip(outs) {
        let id = json!({"bug": j.bug.map_or("control", Mutation::code),
                        "family": j.cfg.cfg.workload.0, "level": j.cfg.cfg.level.label(),
                        "model": j.cfg.model, "slow_replicas": j.cfg.slow_replicas,
                        "seed": j.seed});
        let mut run = o.to_json();
        run["run"] = id.clone();
        c.runs.push(run);
        c.timings
            .push(json!({"run": id, "timing": o.timing_json()}));
        if let Some(m) = j.bug {
            let e = c.bugs.entry(m).or_default();
            e.0.add(o, m.predicted());
            e.1.entry(j.cfg.cfg.workload.0)
                .or_default()
                .add(o, m.predicted());
            if o.core.detected || o.adya.detected() || o.elle.detected() {
                c.first.entry(m).or_insert(*j);
            }
            let ran = o.adya.verdict.status != ExtStatus::NotRun;
            let first_core_only = !c
                .disagreement_jobs
                .iter()
                .any(|k| k.bug == j.bug && k.cfg == j.cfg);
            if ran && o.adya.detected() && !o.core.detected
                || ran && o.core.detected && !o.adya.detected() && first_core_only
            {
                c.disagreement_jobs.push(*j);
            }
        } else {
            let e = c.controls.entry(j.cfg).or_default();
            e.0.add(o, &[]);
            if o.core.detected || o.adya.detected() || o.elle.detected() {
                eprintln!(
                    "FALSE POSITIVE in control: level {} family {} seed {}: anomaly {:?} adya {:?} elle {:?}",
                    j.cfg.cfg.level.label(),
                    j.cfg.cfg.workload.0,
                    j.seed,
                    o.core.classes,
                    o.adya.verdict.anomalies,
                    o.elle.verdict.status.label()
                );
                e.1.push(json!({"seed": j.seed, "anomaly": o.core.detected,
                                    "anomaly_classes": o.core.classes,
                                    "adya": o.adya.detected(), "adya_anomalies": o.adya.verdict.anomalies,
                                    "elle": o.elle.detected()}));
                c.false_positive_jobs.push(*j);
            }
        }
    }
    c
}

fn bug_json(m: Mutation, t: &Triple, fams: &BTreeMap<&str, Triple>) -> Value {
    let (level, _) = targets(m);
    let by_family: Vec<Value> = fams
        .iter()
        .map(|(f, t)| json!({"family": f, "checkers": t.to_json()}))
        .collect();
    json!({"bug": m.code(), "description": describe(m), "level": level.label(),
           "claimed_model": model_for(m), "predicted": m.predicted(),
           "checkers": t.to_json(), "by_family": by_family})
}

fn history_name(j: &Job) -> String {
    format!(
        "{}-{}-{}-seed{}.jsonl",
        j.bug.map_or("control", Mutation::code),
        j.cfg.cfg.level.label(),
        j.cfg.cfg.workload.0,
        j.seed
    )
}

fn write_histories(dir: &Path, keep: &[(Job, &str)], budget: u64) -> Result<Vec<Value>> {
    let hdir = dir.join("histories");
    std::fs::create_dir_all(&hdir)?;
    let mut list = Vec::new();
    for (j, kind) in keep {
        let h: History = config::run_plan(j.cfg, j.bug, j.seed, budget);
        let name = history_name(j);
        std::fs::write(hdir.join(&name), write_history(&h))?;
        list.push(json!({"bug": j.bug.map_or("control", Mutation::code), "file": format!("histories/{name}"),
                         "claimed_model": j.cfg.model, "kind": kind}));
    }
    Ok(list)
}

fn command(a: &PlantArgs) -> String {
    let mut s = format!(
        "anomaly plant --seeds {} --budget {} --out {}",
        a.seeds,
        a.budget,
        a.out.display()
    );
    if !a.only.is_empty() {
        s.push_str(" --only ");
        s.push_str(&a.only.join(","));
    }
    s
}

/// `anomaly plant`. Exit 1 when Anomaly reports a control as violating
/// its claimed model (a false positive).
pub fn run(a: &PlantArgs) -> Result<i32> {
    let scratch = a.out.join(".scratch");
    let ck = Checkers {
        adya: Adya::find(&scratch),
        elle: Elle::find(&scratch),
    };
    let load_start = load_average();
    let t0 = Instant::now();
    let all = jobs(a);
    let outs = execute(&all, a.budget, &ck, a.jobs);
    let wall = t0.elapsed().as_secs_f64();
    let c = collect(&all, &outs);
    std::fs::create_dir_all(&a.out).with_context(|| format!("creating {}", a.out.display()))?;
    let mut keep: Vec<(Job, &str)> = c.first.values().map(|j| (*j, "first-detection")).collect();
    keep.extend(
        c.false_positive_jobs
            .iter()
            .map(|j| (*j, "control-false-positive")),
    );
    for j in &c.disagreement_jobs {
        if !keep.iter().any(|(k, _)| k == j) {
            keep.push((*j, "checker-disagreement"));
        }
    }
    let kept = write_histories(&a.out, &keep, a.budget)?;
    let _ = std::fs::remove_dir_all(&scratch);
    let core_fp: u64 = c.controls.values().map(|(t, _)| t.core.detected()).sum();
    let adya_fp: u64 = c.controls.values().map(|(t, _)| t.adya.detected()).sum();
    let results = json!({
        "generated_by": command(a),
        "params": {"seeds": a.seeds, "budget_txns": a.budget, "processes": config::PROCESSES,
                   "abort_permille": config::ABORT_PERMILLE, "replicas_family_e": config::REPLICAS,
                   "slow_replica_apply_permille": config::SLOW_REPLICA_PERMILLE},
        "checkers": {
            "anomaly": format!("anomaly-core {}", env!("CARGO_PKG_VERSION")),
            "adya": ck.adya.as_ref().map_or_else(|| "not installed".to_string(), Adya::version),
            "elle": if ck.elle.is_some() { "elle-cli (ANOMALY_ELLE_JAR)" } else { ELLE_ABSENT },
        },
        "bugs": c.bugs.iter().map(|(m, (t, f))| bug_json(*m, t, f)).collect::<Vec<_>>(),
        "controls": c.controls.iter().map(|(cfg, (t, fps))| json!({
            "level": cfg.cfg.level.label(), "family": cfg.cfg.workload.0,
            "claimed_model": cfg.model, "slow_replicas": cfg.slow_replicas, "checkers": t.to_json(),
            "false_positives": fps})).collect::<Vec<_>>(),
        "false_positives": {"anomaly": core_fp, "adya": adya_fp},
        "histories": kept,
        "runs": c.runs,
    });
    let timings = json!({
        "generated_by": command(a), "wall_seconds": wall, "threads": a.jobs,
        "load_average_start": load_start, "load_average_end": load_average(),
        "bugs": c.bugs.iter().map(|(m, (t, _))| json!({"bug": m.code(), "checkers": t.timing_json()})).collect::<Vec<_>>(),
        "runs": c.timings,
    });
    std::fs::write(
        a.out.join("results.json"),
        serde_json::to_string_pretty(&results)? + "\n",
    )?;
    std::fs::write(
        a.out.join("timings.json"),
        serde_json::to_string_pretty(&timings)? + "\n",
    )?;
    if a.json {
        println!("{}", serde_json::to_string_pretty(&results)?);
    } else {
        print!("{}", text(&results));
        println!(
            "wall time {wall:.1} s, load average {load_start} -> {}",
            load_average()
        );
    }
    Ok(i32::from(core_fp > 0))
}

fn cell(t: &Value) -> String {
    if t["ran"] == 0 {
        return "not run".into();
    }
    format!(
        "{}/{} med {}",
        t["detected"],
        t["ran"],
        t["median_first_ops"]
            .as_u64()
            .map_or("-".into(), |v| v.to_string())
    )
}

/// Text table of the results.
pub fn text(r: &Value) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "{:<4} {:<5} {:<22} {:<22} {:<10} classes (anomaly)",
        "bug", "level", "anomaly", "adya", "predicted"
    );
    for b in r["bugs"].as_array().into_iter().flatten() {
        let ck = &b["checkers"];
        let classes: Vec<String> = ck["anomaly"]["classes"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| format!("{k}:{v}"))
            .collect();
        let _ = writeln!(
            s,
            "{:<4} {:<5} {:<22} {:<22} {:<10} {}",
            b["bug"].as_str().unwrap_or(""),
            b["level"].as_str().unwrap_or(""),
            cell(&ck["anomaly"]),
            cell(&ck["adya"]),
            format!(
                "{}/{}",
                ck["anomaly"]["predicted_class_fired"], ck["anomaly"]["detected"]
            ),
            classes.join(" ")
        );
    }
    let fp = &r["false_positives"];
    let _ = writeln!(
        s,
        "control false positives: anomaly {}, adya {}",
        fp["anomaly"], fp["adya"]
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_plant_run_writes_evidence() {
        let dir = std::env::temp_dir().join(format!("anomaly-plant-{}", std::process::id()));
        let a = PlantArgs {
            seeds: 1,
            budget: 40,
            out: dir.clone(),
            jobs: 2,
            json: false,
            only: vec!["B6".into(), "P3".into()],
        };
        assert_eq!(jobs(&a).len(), 8 + 8);
        let code = run(&a).unwrap();
        assert_eq!(code, 0);
        let r: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("results.json")).unwrap())
                .unwrap();
        assert_eq!(r["bugs"].as_array().unwrap().len(), 2);
        assert!(text(&r).contains("B6"));
        assert!(command(&a).contains("--only B6,P3"));
        for m in Mutation::ALL {
            assert_ne!(describe(m), "");
        }
        assert_ne!(load_average(), "");
        let _ = std::fs::remove_dir_all(dir);
    }
}
