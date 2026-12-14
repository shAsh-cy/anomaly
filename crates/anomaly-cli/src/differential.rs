//! `anomaly differential`: Anomaly's per-model verdict against adya's (and
//! Elle's, when installed) on family D histories: reference-engine runs at
//! every level, plus any history files given (for example local
//! PostgreSQL runs). Every disagreement is listed for explanation.

use crate::enumerate_cmd::MODELS;
use crate::oracles::{Adya, ELLE_ABSENT, Elle, ExtStatus};
use crate::plant::config::{self, Config, WorkloadKey};
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::{History, write_history};
use anomaly_history::{Family, Verdict};
use anomaly_refdb::Level;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Options.
#[derive(Debug, Clone)]
pub struct DiffArgs {
    /// Seeds per engine level.
    pub seeds: u64,
    /// Transactions per engine run.
    pub budget: u64,
    /// Extra family D history files.
    pub histories: Vec<PathBuf>,
    /// Output directory.
    pub out: PathBuf,
}

#[derive(Debug, Default, Clone, Copy)]
struct Cell {
    histories: u64,
    agree: u64,
    anomaly_only: u64,
    other_only: u64,
    other_not_run: u64,
}

/// Per-model Anomaly verdicts: (inconsistent, classes).
fn core_verdicts(h: &History) -> BTreeMap<String, (bool, Vec<String>)> {
    let r = check(h, &CheckOptions::default());
    r.models
        .iter()
        .map(|m| {
            let mut classes: Vec<String> = r
                .anomalies
                .iter()
                .filter(|a| m.anomalies.contains(&a.id))
                .map(|a| a.name.clone())
                .collect();
            classes.sort();
            classes.dedup();
            (
                m.model.clone(),
                (m.verdict == Verdict::Inconsistent, classes),
            )
        })
        .collect()
}

struct Source {
    label: String,
    seed: Option<u64>,
    file: Option<String>,
    history: History,
}

fn sources(a: &DiffArgs) -> Result<Vec<Source>> {
    let mut out = Vec::new();
    for level in Level::ALL {
        let cfg = Config {
            level,
            workload: WorkloadKey("d"),
        };
        for seed in 0..a.seeds {
            out.push(Source {
                label: format!("refdb-{}", level.label()),
                seed: Some(seed),
                file: None,
                history: config::run(cfg, None, seed, a.budget),
            });
        }
    }
    for p in &a.histories {
        let h = crate::convert_cmd::load(p)?;
        if h.header.workload != Family::D {
            bail!("{} is not a family D history", p.display());
        }
        out.push(Source {
            label: h.header.target.clone(),
            seed: None,
            file: Some(p.display().to_string()),
            history: h,
        });
    }
    Ok(out)
}

fn compare(
    s: &Source,
    adya: &Adya,
    elle: Option<&Elle>,
    cells: &mut BTreeMap<(String, String), Cell>,
    disagreements: &mut Vec<Value>,
) {
    let core = core_verdicts(&s.history);
    for model in MODELS {
        let (bad, classes) = core.get(model).cloned().unwrap_or_default();
        let v = adya.check(&s.history, model);
        let c = cells
            .entry((s.label.clone(), model.to_string()))
            .or_default();
        c.histories += 1;
        let elle_status = elle.map_or(ExtStatus::NotRun, |e| e.check(&s.history, model).status);
        let other_bad = match v.status {
            ExtStatus::Invalid => true,
            ExtStatus::Valid => false,
            _ => {
                c.other_not_run += 1;
                disagreements.push(json!({"source": s.label, "seed": s.seed, "file": s.file,
                    "model": model, "anomaly": bad, "anomaly_classes": classes,
                    "adya": v.status.label(), "adya_note": v.note}));
                continue;
            }
        };
        match (bad, other_bad) {
            (true, false) => c.anomaly_only += 1,
            (false, true) => c.other_only += 1,
            _ => {
                c.agree += 1;
                continue;
            }
        }
        disagreements.push(json!({"source": s.label, "seed": s.seed, "file": s.file,
            "model": model, "anomaly": bad, "anomaly_classes": classes,
            "adya": v.status.label(), "adya_anomalies": v.anomalies,
            "elle": elle_status.label()}));
    }
}

fn command(a: &DiffArgs) -> String {
    let mut s = format!(
        "anomaly differential --seeds {} --budget {} --out {}",
        a.seeds,
        a.budget,
        a.out.display()
    );
    for h in &a.histories {
        s.push(' ');
        s.push_str(&h.display().to_string());
    }
    s
}

/// `anomaly differential`. Writes `results.json` and the histories with
/// disagreements under `histories/`.
pub fn run(a: &DiffArgs) -> Result<i32> {
    let scratch = a.out.join(".scratch");
    let Some(adya) = Adya::find(&scratch) else {
        bail!("adya is not installed (tools/oracles/install-adya.sh)");
    };
    let elle = Elle::find(&scratch);
    let mut cells = BTreeMap::new();
    let mut dis = Vec::new();
    let srcs = sources(a)?;
    let mut seen = Vec::new();
    for s in &srcs {
        let r = check(&s.history, &CheckOptions::default());
        seen.push(json!({"source": s.label, "seed": s.seed, "file": s.file,
                         "classes": crate::experiment::all_classes(&r)}));
        let before = dis.len();
        compare(s, &adya, elle.as_ref(), &mut cells, &mut dis);
        if dis.len() > before && s.file.is_none() {
            keep(&a.out, s)?;
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let rows: Vec<Value> = cells
        .iter()
        .map(|((src, model), c)| {
            json!({"source": src, "model": model, "histories": c.histories, "agree": c.agree,
                   "anomaly_only": c.anomaly_only, "adya_only": c.other_only,
                   "adya_unknown_or_error": c.other_not_run})
        })
        .collect();
    let v = json!({"generated_by": command(a), "adya": adya.version(),
                   "elle": if elle.is_some() { "elle-cli (ANOMALY_ELLE_JAR)" } else { ELLE_ABSENT },
                   "rows": rows, "disagreements": dis, "histories": seen});
    std::fs::create_dir_all(&a.out).with_context(|| format!("creating {}", a.out.display()))?;
    std::fs::write(
        a.out.join("results.json"),
        serde_json::to_string_pretty(&v)? + "\n",
    )?;
    for r in &rows {
        println!(
            "{:<14} {:<36} n={} agree={} anomaly_only={} adya_only={} adya_unknown={}",
            r["source"].as_str().unwrap_or(""),
            r["model"].as_str().unwrap_or(""),
            r["histories"],
            r["agree"],
            r["anomaly_only"],
            r["adya_only"],
            r["adya_unknown_or_error"]
        );
    }
    println!("disagreements: {}", dis.len());
    Ok(0)
}

fn keep(out: &Path, s: &Source) -> Result<()> {
    let dir = out.join("histories");
    std::fs::create_dir_all(&dir)?;
    let name = format!("{}-seed{}.jsonl", s.label, s.seed.unwrap_or(0));
    std::fs::write(dir.join(name), write_history(&s.history))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_differential() {
        let dir = std::env::temp_dir().join(format!("anomaly-diff-{}", std::process::id()));
        let a = DiffArgs {
            seeds: 1,
            budget: 20,
            histories: vec![],
            out: dir.clone(),
        };
        assert!(command(&a).contains("--seeds 1"));
        if Adya::find(&dir.join("s")).is_some() {
            assert_eq!(run(&a).unwrap(), 0);
            let v: Value =
                serde_json::from_str(&std::fs::read_to_string(dir.join("results.json")).unwrap())
                    .unwrap();
            assert_eq!(v["rows"].as_array().unwrap().len(), 5 * 8);
        }
        let h = config::run(
            Config {
                level: Level::SnapshotIsolation,
                workload: WorkloadKey("d"),
            },
            None,
            0,
            20,
        );
        assert_eq!(core_verdicts(&h).len(), 8);
        let _ = std::fs::remove_dir_all(dir);
    }
}
