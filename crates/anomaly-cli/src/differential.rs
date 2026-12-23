//! `anomaly differential`: Anomaly's per-model verdict against adya's and
//! Elle's on family D histories. Sources: reference-engine runs at every
//! level, seeded, with sizes spread log-uniformly over a range of history
//! operations, plus any history files given (for example local PostgreSQL
//! runs). Every disagreement is listed with a category when its cause is
//! recognisable (`differential_cmp`); the engine histories of the others
//! are kept for classification by hand.

use crate::differential_cmp::{Core, Other, Tally, category, outcome};
use crate::differential_sum::{
    by_category, crosscheck, print_timing, size_summary, target_ops, totals,
};
use crate::elle_jvm::ElleConfig;
use crate::enumerate_cmd::MODELS;
use crate::oracles::{Adya, ELLE_ABSENT, Elle, ExtStatus, ExtVerdict};
use crate::plant::config::{self, Config, WorkloadKey};
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::{History, write_history};
use anomaly_history::{Family, Verdict};
use anomaly_refdb::Level;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Options.
#[derive(Debug, Clone)]
pub struct DiffArgs {
    /// Reference-engine histories (levels in turn, seed = index).
    pub count: u64,
    /// Smallest target size in history operations.
    pub min_ops: u64,
    /// Largest target size in history operations.
    pub max_ops: u64,
    /// Extra family D history files.
    pub histories: Vec<PathBuf>,
    /// Output directory.
    pub out: PathBuf,
    /// Results file name inside `out`.
    pub name: String,
    /// Worker threads (each with its own Elle JVM).
    pub jobs: usize,
    /// Elle limits.
    pub elle: ElleConfig,
    /// Leave the per-history list out of the results file.
    pub brief: bool,
    /// One Elle run per model instead of one run per group of models with
    /// derived per-model verdicts ([`Elle::check_models`]).
    pub elle_per_model: bool,
    /// Also run Elle once per model on the first this many engine
    /// histories and compare with the derived verdicts.
    pub elle_crosscheck: u64,
    /// Sources (labels such as `refdb-ru`) whose histories Elle does not
    /// check; their Elle verdicts are `not-run`.
    pub elle_skip: Vec<String>,
}

/// One history to compare.
pub(crate) struct Source {
    pub(crate) label: String,
    pub(crate) seed: Option<u64>,
    pub(crate) file: Option<String>,
}

/// Everything learnt about one history.
pub(crate) struct Checked {
    pub(crate) src: Source,
    pub(crate) ops: usize,
    pub(crate) history: History,
    pub(crate) core: BTreeMap<String, Core>,
    pub(crate) classes: Vec<String>,
    pub(crate) adya: BTreeMap<String, Other>,
    pub(crate) elle: BTreeMap<String, Other>,
    /// Elle once per model, for the cross-check.
    pub(crate) elle_each: Option<BTreeMap<String, Other>>,
    /// Wall seconds of Anomaly, adya and Elle on this history (printed,
    /// not written: timings are not deterministic).
    pub(crate) secs: [f64; 3],
}

fn engine(i: u64, a: &DiffArgs) -> (Source, History) {
    let level = Level::ALL[usize::try_from(i).unwrap_or(0) % Level::ALL.len()];
    let cfg = Config {
        level,
        workload: WorkloadKey("d"),
    };
    // A transaction is an invocation and a completion.
    let budget = (target_ops(i, a.min_ops, a.max_ops) / 2).max(1);
    let h = config::run(cfg, None, i, budget);
    let src = Source {
        label: format!("refdb-{}", level.label()),
        seed: Some(i),
        file: None,
    };
    (src, h)
}

fn core_verdicts(h: &History) -> (BTreeMap<String, Core>, Vec<String>) {
    let r = check(h, &CheckOptions::default());
    let per = r
        .models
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
            let bad = m.verdict == Verdict::Inconsistent;
            (m.model.clone(), Core { bad, classes })
        })
        .collect();
    (per, crate::experiment::all_classes(&r))
}

fn other(v: ExtVerdict) -> Other {
    Other {
        status: v.status,
        anomalies: v.anomalies,
    }
}

fn elle_verdicts(h: &History, elle: Option<&Elle>, per_model: bool) -> BTreeMap<String, Other> {
    let Some(el) = elle else {
        return MODELS
            .iter()
            .map(|m| (m.to_string(), other(ExtVerdict::not_run(ELLE_ABSENT))))
            .collect();
    };
    if per_model {
        return MODELS
            .iter()
            .map(|m| (m.to_string(), other(el.check(h, m))))
            .collect();
    }
    el.check_models(h, &MODELS)
        .into_iter()
        .map(|(m, v)| (m, other(v)))
        .collect()
}

fn check_one(
    src: Source,
    h: History,
    adya: &Adya,
    elle: Option<&Elle>,
    per_model: bool,
    cross: bool,
) -> Checked {
    let t0 = Instant::now();
    let (core, classes) = core_verdicts(&h);
    let t1 = Instant::now();
    let mut a = BTreeMap::new();
    for m in MODELS {
        a.insert(m.to_string(), other(adya.check(&h, m)));
    }
    let t2 = Instant::now();
    let e = elle_verdicts(&h, elle, per_model);
    let secs = [
        (t1 - t0).as_secs_f64(),
        (t2 - t1).as_secs_f64(),
        t2.elapsed().as_secs_f64(),
    ];
    let elle_each = (cross && !per_model && elle.is_some()).then(|| elle_verdicts(&h, elle, true));
    Checked {
        src,
        ops: h.ops.len(),
        history: h,
        core,
        classes,
        adya: a,
        elle: e,
        elle_each,
        secs,
    }
}

fn load_files(a: &DiffArgs) -> Result<Vec<(Source, History)>> {
    let mut out = Vec::new();
    for p in &a.histories {
        let h = crate::convert_cmd::load(p)?;
        if h.header.workload != Family::D {
            bail!("{} is not a family D history", p.display());
        }
        out.push((
            Source {
                label: h.header.target.clone(),
                seed: None,
                file: Some(p.display().to_string()),
            },
            h,
        ));
    }
    Ok(out)
}

/// Check every source on `jobs` threads; results in source order.
fn check_all(a: &DiffArgs, adya: &Adya, elle: Option<&Elle>) -> Result<Vec<Checked>> {
    let files = Mutex::new(load_files(a)?.into_iter().map(Some).collect::<Vec<_>>());
    let n_files = files.lock().map_or(0, |f| f.len());
    let total = usize::try_from(a.count).unwrap_or(usize::MAX) + n_files;
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, Checked)>> = Mutex::new(Vec::with_capacity(total));
    std::thread::scope(|s| {
        for _ in 0..a.jobs.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= total {
                        break;
                    }
                    let (src, h) = if i < n_files {
                        let taken = files.lock().ok().and_then(|mut f| f[i].take());
                        let Some(x) = taken else { continue };
                        x
                    } else {
                        engine((i - n_files) as u64, a)
                    };
                    let cross = i >= n_files && ((i - n_files) as u64) < a.elle_crosscheck;
                    let skip = a.elle_skip.contains(&src.label);
                    let el = if skip { None } else { elle };
                    let mut c = check_one(src, h, adya, el, a.elle_per_model, cross);
                    if skip {
                        for o in c.elle.values_mut() {
                            *o = other(ExtVerdict::not_run("skipped (--elle-skip)"));
                        }
                    }
                    if let Ok(mut d) = done.lock() {
                        d.push((i, c));
                    }
                }
            });
        }
    });
    let mut v = done.into_inner().unwrap_or_default();
    v.sort_by_key(|(i, _)| *i);
    Ok(v.into_iter().map(|(_, c)| c).collect())
}

#[derive(Default)]
struct Cell {
    histories: u64,
    adya: Tally,
    elle: Tally,
}

fn disagreements(c: &Checked, out: &mut Vec<Value>) -> bool {
    let mut unexplained = false;
    let ser = c.core.get("serializable").cloned().unwrap_or_default();
    for m in MODELS {
        let core = c.core.get(m).cloned().unwrap_or_default();
        for (who, map) in [("adya", &c.adya), ("elle", &c.elle)] {
            let Some(o) = map.get(m) else { continue };
            if o.status == ExtStatus::NotRun
                || outcome(&core, o) == crate::differential_cmp::Outcome::Agree
            {
                continue;
            }
            let cat = category(m, &core, o, &ser);
            unexplained |= cat.is_none();
            out.push(
                json!({"source": c.src.label, "seed": c.src.seed, "file": c.src.file,
                "ops": c.ops, "model": m, "checker": who, "anomaly": core.bad,
                "anomaly_classes": core.classes, "other": o.status.label(),
                "other_anomalies": o.anomalies,
                "category": cat.unwrap_or("unclassified")}),
            );
        }
    }
    unexplained
}

fn command(a: &DiffArgs) -> String {
    let mut s = format!(
        "anomaly differential --count {} --min-ops {} --max-ops {} --jobs {} --elle-timeout {} --elle-heap {} --elle-cycle-search-ms {} --out {} --name {}{}",
        a.count,
        a.min_ops,
        a.max_ops,
        a.jobs,
        a.elle.timeout.as_secs(),
        a.elle.heap,
        a.elle.cycle_search_ms.unwrap_or(1000),
        a.out.display(),
        a.name,
        if a.brief { " --brief" } else { "" }
    );
    if a.elle_per_model {
        s.push_str(" --elle-per-model");
    }
    for l in &a.elle_skip {
        s.push_str(" --elle-skip ");
        s.push_str(l);
    }
    if a.elle_crosscheck > 0 {
        s.push_str(" --elle-crosscheck ");
        s.push_str(&a.elle_crosscheck.to_string());
    }
    for h in &a.histories {
        s.push(' ');
        s.push_str(&h.display().to_string());
    }
    s
}

/// `anomaly differential`. Writes `out/name` and the engine histories
/// with unclassified disagreements under `out/histories/`.
pub fn run(a: &DiffArgs) -> Result<i32> {
    let scratch = a.out.join(".scratch");
    let Some(adya) = Adya::find(&scratch) else {
        bail!("adya is not installed (tools/oracles/install-adya.sh)");
    };
    let elle = Elle::find(&scratch).map(|e| e.with_config(a.elle.clone()));
    let checked = check_all(a, &adya, elle.as_ref())?;
    let _ = std::fs::remove_dir_all(kept_dir(a));
    let mut cells: BTreeMap<(String, String), Cell> = BTreeMap::new();
    let mut dis = Vec::new();
    let mut seen = Vec::new();
    let mut sizes: Vec<usize> = Vec::new();
    for c in &checked {
        for m in MODELS {
            let cell = cells
                .entry((c.src.label.clone(), m.to_string()))
                .or_default();
            let core = c.core.get(m).cloned().unwrap_or_default();
            cell.histories += 1;
            if let Some(o) = c.adya.get(m) {
                cell.adya.add(&core, o);
            }
            if let Some(o) = c.elle.get(m) {
                cell.elle.add(&core, o);
            }
        }
        if disagreements(c, &mut dis) && c.src.file.is_none() {
            keep(&kept_dir(a), c)?;
        }
        sizes.push(c.ops);
        if !a.brief {
            let ss = c
                .elle
                .get("strict-serializable")
                .map(|o| o.anomalies.clone());
            let ev: BTreeMap<&String, &str> =
                c.elle.iter().map(|(m, o)| (m, o.status.label())).collect();
            seen.push(
                json!({"source": c.src.label, "seed": c.src.seed, "file": c.src.file,
                             "ops": c.ops, "classes": c.classes, "elle": ev,
                             "elle_strict_serializable": ss}),
            );
        }
    }
    let elle_cfg = elle.as_ref().map(|e| e.config().to_json());
    let elle_name = elle
        .as_ref()
        .map_or_else(|| ELLE_ABSENT.to_string(), Elle::version);
    drop(elle);
    let _ = std::fs::remove_dir_all(&scratch);
    let rows: Vec<Value> = cells
        .iter()
        .map(|((src, model), c)| {
            json!({"source": src, "model": model, "histories": c.histories,
                   "adya": c.adya.to_json(), "elle": c.elle.to_json()})
        })
        .collect();
    sizes.sort_unstable();
    let v = json!({"generated_by": command(a), "adya": adya.version(), "elle": elle_name,
                   "elle_config": elle_cfg, "sizes": size_summary(&sizes),
                   "totals": totals(&rows), "by_category": by_category(&dis),
                   "elle_crosscheck": crosscheck(&checked),
                   "rows": rows, "disagreements": dis, "histories": seen});
    std::fs::create_dir_all(&a.out).with_context(|| format!("creating {}", a.out.display()))?;
    std::fs::write(
        a.out.join(&a.name),
        serde_json::to_string_pretty(&v)? + "\n",
    )?;
    println!("{}", serde_json::to_string_pretty(&v["totals"])?);
    println!("{}", serde_json::to_string_pretty(&v["by_category"])?);
    print_timing(&checked);
    Ok(0)
}

/// Directory for kept histories: `histories` for `results.json`,
/// `<stem>-histories` for other result names.
fn kept_dir(a: &DiffArgs) -> PathBuf {
    match a.name.strip_suffix(".json") {
        Some("results") | None => a.out.join("histories"),
        Some(stem) => a.out.join(format!("{stem}-histories")),
    }
}

fn keep(dir: &Path, c: &Checked) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let name = format!("{}-seed{}.jsonl", c.src.label, c.src.seed.unwrap_or(0));
    std::fs::write(dir.join(name), write_history(&c.history))?;
    Ok(())
}

#[cfg(test)]
#[path = "differential_tests.rs"]
mod tests;
