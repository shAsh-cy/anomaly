//! `anomaly experiment c2`: the predicate headline on local PostgreSQL.
//! For each profile (the random mix and the `skew` profile of ADR 0020),
//! families A and C at READ COMMITTED, REPEATABLE READ and SERIALIZABLE,
//! with and without the `attr` index; each history is checked by Anomaly
//! and by adya and Elle on its item projection. Profiles are kept apart
//! in the results: the skew profile was designed to provoke predicate
//! write skew, so its rates say nothing about the random mix.

use super::{judge, label, summary};
use crate::oracles::{Adya, ELLE_ABSENT, Elle, ExtStatus};
use crate::run_cmd::{self, RunArgs};
use anomaly_target::Isolation;
use anomaly_workload::Profile;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Options.
#[derive(Debug, Clone)]
pub struct C2Args {
    /// Seeds per (profile, family, level, index variant).
    pub seeds: u64,
    /// Wall time per run.
    pub duration: Duration,
    /// Transaction cap per run.
    pub max_txns: u64,
    /// Client processes for the random profile.
    pub processes: u32,
    /// Client processes for the skew profile.
    pub skew_processes: u32,
    /// Profiles to run, in order.
    pub profiles: Vec<Profile>,
    /// Output directory.
    pub out: PathBuf,
    /// The command line, for the file header.
    pub command: String,
}

const LEVELS: [Isolation; 3] = [
    Isolation::ReadCommitted,
    Isolation::RepeatableRead,
    Isolation::Serializable,
];

/// The headline: Anomaly rules out serializability while neither adya
/// nor Elle, given the item projection, does; adya must have accepted
/// it. Elle counts when it ran ([`basis`] says which checkers did).
pub fn headline(v: &Value) -> bool {
    v["anomaly"]["serializable_violated"] == true
        && v["adya"]["serializable"]["status"] == ExtStatus::Valid.label()
        && v["elle"]["serializable"]["status"] != ExtStatus::Invalid.label()
}

/// The external checkers whose verdict a headline rests on.
fn basis(v: &Value) -> Vec<&'static str> {
    let mut b = vec!["adya"];
    if v["elle"]["serializable"]["status"] == ExtStatus::Valid.label() {
        b.push("elle");
    }
    b
}

/// Counts over the runs of one cell.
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
        for who in ["adya", "elle"] {
            for m in ["claimed", "serializable"] {
                bump(&format!("{who}_{m}"), v[who][m]["status"] == "invalid");
                bump(
                    &format!("{who}_{m}_not_run"),
                    v[who][m]["status"] == "not-run",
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

    fn to_json(&self, key: Value) -> Value {
        let mut v = key;
        v["runs"] = json!(self.runs);
        v["counts"] = json!(self.counts);
        v["serializable_classes"] = json!(self.classes);
        v
    }
}

/// One configuration of the experiment.
#[derive(Debug, Clone, Copy)]
struct Cell {
    profile: Profile,
    family: &'static str,
    level: Isolation,
    unindexed: bool,
}

impl Cell {
    fn variant(self) -> &'static str {
        if self.unindexed {
            "unindexed"
        } else {
            "indexed"
        }
    }

    fn workload(self) -> String {
        match self.profile {
            Profile::Random => self.family.to_string(),
            Profile::Skew => format!("{}-skew", self.family),
        }
    }

    fn history_name(self, seed: u64) -> String {
        format!(
            "pg-{}-{}-{}-seed{seed}.jsonl",
            label(self.level),
            self.workload(),
            self.variant()
        )
    }
}

/// External checkers and where histories are kept.
struct Ctx<'a> {
    args: &'a C2Args,
    root: &'a Path,
    adya: Option<Adya>,
    elle: Option<Elle>,
    hist_dir: PathBuf,
}

/// Run one seed of one cell and judge its history.
async fn one_run(cx: &Ctx<'_>, cell: Cell, seed: u64) -> Result<Value> {
    let a = cx.args;
    let processes = match cell.profile {
        Profile::Random => a.processes,
        Profile::Skew => a.skew_processes,
    };
    let run_args = RunArgs {
        target: "postgres".into(),
        workload: cell.family.into(),
        profile: cell.profile,
        seed,
        duration: a.duration,
        faults: run_cmd::parse_faults("none")?,
        level: Some(cell.level),
        processes,
        max_txns: Some(a.max_txns),
        keep_tables: false,
        unindexed: cell.unindexed,
        runs_dir: cx.root.join("runs"),
        budget_dir: anomaly_runner::ledger::user_budget_dir()?,
    };
    let (s, _) = run_cmd::execute(run_args, cx.root).await?;
    let h = crate::convert_cmd::load(&s.history)?;
    let mut v = judge(&h, cell.level, cx.adya.as_ref(), cx.elle.as_ref());
    let head = headline(&v);
    v["headline"] = json!(head);
    if head {
        v["headline_basis"] = json!(basis(&v));
    }
    // Headline histories are kept, and so is every run whose claimed
    // model either checker rules out, for hand-checking.
    let keep = head
        || v["anomaly"]["claimed_violated"] == true
        || v["adya"]["claimed"]["status"] == "invalid"
        || v["elle"]["claimed"]["status"] == "invalid";
    if keep {
        let name = cell.history_name(seed);
        std::fs::copy(&s.history, cx.hist_dir.join(&name))?;
        v["history"] = json!(format!("histories/{name}"));
    }
    v["run"] = json!({"profile": cell.profile.label(), "family": cell.family,
                      "workload": cell.workload(), "level": label(cell.level),
                      "variant": cell.variant(), "seed": seed, "processes": processes,
                      "stop": s.stop_reason});
    Ok(v)
}

/// Remove histories an earlier run kept: only this run's stay.
fn fresh_history_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        if p.extension().is_some_and(|x| x == "jsonl") {
            std::fs::remove_file(&p).with_context(|| format!("removing {}", p.display()))?;
        }
    }
    Ok(())
}

/// Every cell, profile first.
fn cells(profiles: &[Profile]) -> Vec<Cell> {
    let mut v = Vec::new();
    for &profile in profiles {
        for family in ["a", "c"] {
            for level in LEVELS {
                for unindexed in [false, true] {
                    v.push(Cell {
                        profile,
                        family,
                        level,
                        unindexed,
                    });
                }
            }
        }
    }
    v
}

/// `anomaly experiment c2`.
pub async fn c2(args: &C2Args, root: &Path) -> Result<i32> {
    let a = args;
    run_cmd::init("postgres", root).await?;
    let scratch = a.out.join(".scratch");
    let cx = Ctx {
        args: a,
        root,
        adya: Adya::find(&scratch),
        elle: Elle::find(&scratch),
        hist_dir: a.out.join("histories"),
    };
    fresh_history_dir(&cx.hist_dir)?;
    let mut runs = Vec::new();
    let mut by_family: BTreeMap<(&str, &str, &str, &str), Agg> = BTreeMap::new();
    let mut by_cell: BTreeMap<(&str, &str, &str), Agg> = BTreeMap::new();
    for cell in cells(&a.profiles) {
        for seed in 0..a.seeds {
            let verdict = one_run(&cx, cell, seed).await?;
            let profile = cell.profile.label();
            let (level, variant) = (label(cell.level), cell.variant());
            println!(
                "{} {level} {variant} seed {seed}: {}",
                cell.workload(),
                summary(&verdict)
            );
            by_family
                .entry((profile, cell.family, level, variant))
                .or_default()
                .add(&verdict);
            by_cell
                .entry((profile, level, variant))
                .or_default()
                .add(&verdict);
            runs.push(verdict);
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let table: Vec<Value> = by_family
        .iter()
        .map(|((p, f, l, x), g)| {
            g.to_json(json!({"profile": p, "family": f, "level": l, "variant": x}))
        })
        .collect();
    let cells: Vec<Value> = by_cell
        .iter()
        .map(|((p, l, x), g)| g.to_json(json!({"profile": p, "level": l, "variant": x})))
        .collect();
    let out = json!({
        "generated_by": a.command,
        "target": "local PostgreSQL (ANOMALY_PG_BIN)",
        "params": {"seeds": a.seeds, "duration_seconds": a.duration.as_secs(),
                   "max_txns": a.max_txns, "processes": a.processes,
                   "skew_processes": a.skew_processes,
                   "profiles": a.profiles.iter().map(|p| p.label()).collect::<Vec<_>>()},
        "adya": cx.adya.as_ref().map_or_else(|| "not installed".into(), Adya::version),
        "elle": if cx.elle.is_some() { "elle-cli (ANOMALY_ELLE_JAR)" } else { ELLE_ABSENT },
        "cells": cells,
        "table": table,
        "runs": runs,
    });
    std::fs::write(
        a.out.join("results.json"),
        serde_json::to_string_pretty(&out)? + "\n",
    )?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(anomaly: bool, adya: &str, elle: &str) -> Value {
        json!({"anomaly": {"serializable_violated": anomaly, "claimed_violated": false,
                           "serializable_classes": ["G2"]},
               "adya": {"serializable": {"status": adya}, "claimed": {"status": adya}},
               "elle": {"serializable": {"status": elle}, "claimed": {"status": elle}}})
    }

    #[test]
    fn headlines_cells_and_counts() {
        assert!(headline(&verdict(true, "valid", "not-run")));
        assert!(headline(&verdict(true, "valid", "valid")));
        assert!(!headline(&verdict(true, "valid", "invalid")));
        assert!(!headline(&verdict(true, "invalid", "valid")));
        assert!(!headline(&verdict(false, "valid", "valid")));
        assert_eq!(basis(&verdict(true, "valid", "valid")), ["adya", "elle"]);
        assert_eq!(basis(&verdict(true, "valid", "not-run")), ["adya"]);
        let cs = cells(&[Profile::Random, Profile::Skew]);
        assert_eq!(cs.len(), 24);
        assert_eq!(cs[0].workload(), "a");
        assert_eq!(cs[12].workload(), "a-skew");
        assert_eq!(cs[13].history_name(4), "pg-rc-a-skew-unindexed-seed4.jsonl");
        let mut g = Agg::default();
        g.add(&verdict(true, "valid", "not-run"));
        g.add(&verdict(false, "invalid", "not-run"));
        let j = g.to_json(json!({"profile": "skew"}));
        assert_eq!(j["runs"], 2);
        assert_eq!(j["counts"]["headline"], 1);
        assert_eq!(j["counts"]["adya_serializable"], 1);
        assert_eq!(j["counts"]["elle_serializable_not_run"], 2);
        assert_eq!(j["serializable_classes"]["G2"], 2);
    }

    /// The skew profile end to end on a local PostgreSQL cluster started
    /// in a short scratch root (ADR 0014) and stopped at the end. No run
    /// may violate the level's claimed model (R2).
    #[test]
    fn skew_profile_on_local_postgres() {
        let Some(bin) = std::env::var_os("ANOMALY_PG_BIN") else {
            eprintln!("skipping: ANOMALY_PG_BIN is not set");
            return;
        };
        let root = std::env::temp_dir().join(format!("anomaly-c2pg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let a = C2Args {
            seeds: 1,
            duration: Duration::from_secs(5),
            max_txns: 30,
            processes: 4,
            skew_processes: 8,
            profiles: vec![Profile::Skew],
            out: root.join("out"),
            command: "test".into(),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let res = rt.block_on(c2(&a, &root));
        let _ = std::process::Command::new(std::path::Path::new(&bin).join("pg_ctl"))
            .args(["stop", "-m", "fast", "-D"])
            .arg(root.join(".local-data/pg/main"))
            .output();
        assert_eq!(res.unwrap(), 0);
        let r: Value =
            serde_json::from_str(&std::fs::read_to_string(a.out.join("results.json")).unwrap())
                .unwrap();
        let runs = r["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 12);
        for v in runs {
            assert_eq!(v["run"]["profile"], "skew", "{v}");
            assert_eq!(v["anomaly"]["claimed_violated"], false, "{v}");
            assert!(v["classes"]["anomaly"].is_array(), "{v}");
        }
        assert_eq!(r["cells"].as_array().unwrap().len(), 6);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_histories_are_removed() {
        let d = std::env::temp_dir().join(format!("anomaly-c2-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("old.jsonl"), "x").unwrap();
        std::fs::write(d.join("keep.txt"), "x").unwrap();
        fresh_history_dir(&d).unwrap();
        assert!(!d.join("old.jsonl").exists() && d.join("keep.txt").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
