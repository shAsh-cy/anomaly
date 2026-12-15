//! One family and size: the history file, the guarded Anomaly runs and,
//! on family D, the guarded adya and Elle runs, with the summary
//! statistics the generated document reads.

use super::guard::{LoadSource, Sleeper};
use super::tools::{self, Outcome};
use super::{BenchCli, host};
use anomaly_history::HISTORY_VERSION;
use anomaly_history::io::write_history;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Runs the measurements of one invocation.
pub struct Runner<'a> {
    c: &'a BenchCli,
    src: &'a mut dyn LoadSource,
    sleep: &'a mut dyn Sleeper,
    /// Per external tool, why its later runs are skipped (a timeout or
    /// out-of-memory end at a smaller or equal size).
    gave_up: BTreeMap<&'static str, String>,
    elle: Result<(PathBuf, PathBuf), String>,
}

/// Median, minimum and maximum, or null without values.
pub fn stats(xs: &[f64]) -> Value {
    let mut s = xs.to_vec();
    s.sort_by(f64::total_cmp);
    match (s.first(), s.last()) {
        (Some(lo), Some(hi)) => {
            json!({"median": s[(s.len() - 1) / 2], "min": lo, "max": hi, "n": s.len()})
        }
        _ => Value::Null,
    }
}

fn stage(v: &Value, name: &str) -> f64 {
    v["stages"][name].as_f64().unwrap_or(0.0)
}

/// Floor seconds of one Anomaly run: reading plus the `parse` stage.
pub fn floor(v: &Value) -> f64 {
    v["read_seconds"].as_f64().unwrap_or(0.0) + stage(v, "parse")
}

fn total(v: &Value) -> f64 {
    v["read_seconds"].as_f64().unwrap_or(0.0) + v["check_seconds"].as_f64().unwrap_or(0.0)
}

fn ok(runs: &[Value]) -> Vec<&Value> {
    runs.iter().filter(|r| r["status"] == "ok").collect()
}

/// One line for the terminal.
pub fn summary(v: &Value) -> String {
    let m = |k: &str| v[k]["median"].to_string();
    format!(
        "{} {}: floor {} s, total {} s, predicate {} s, adya {} s, elle {} s",
        v["family"].as_str().unwrap_or("?"),
        v["size"],
        m("floor_seconds"),
        m("total_seconds"),
        m("predicate_seconds"),
        m("adya_seconds"),
        m("elle_seconds")
    )
}

/// Anomaly summary statistics over the completed runs.
fn anomaly_stats(runs: &[Value], ops: u64) -> Value {
    let done = ok(runs);
    let col = |f: &dyn Fn(&Value) -> f64| stats(&done.iter().map(|v| f(v)).collect::<Vec<_>>());
    let order: Vec<String> = done
        .first()
        .and_then(|v| v["stage_order"].as_array())
        .map_or_else(Vec::new, |a| {
            a.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        });
    let stages: serde_json::Map<String, Value> = order
        .iter()
        .map(|s| (s.clone(), col(&|v| stage(v, s))))
        .collect();
    #[allow(clippy::cast_precision_loss)] // operation counts below 2^52
    let per_op = |v: &Value| v["vm_hwm_bytes"].as_f64().unwrap_or(0.0) / (ops.max(1) as f64);
    json!({
        "floor_seconds": col(&floor),
        "total_seconds": col(&total),
        "total_over_floor": col(&|v| total(v) / floor(v).max(1e-9)),
        "predicate_seconds": col(&|v| stage(v, "predicate-edges")),
        "predicate_over_floor": col(&|v| stage(v, "predicate-edges") / floor(v).max(1e-9)),
        "item_seconds": col(&|v| stage(v, "item-edges")),
        "stage_order": order,
        "stages": stages,
        "peak_bytes": col(&|v| v["vm_hwm_bytes"].as_f64().unwrap_or(0.0)),
        "peak_bytes_per_op": col(&per_op),
    })
}

fn measure(file: &Path) -> Value {
    let o = std::env::current_exe()
        .and_then(|exe| Command::new(exe).arg("bench-child").arg(file).output());
    let parsed = match o {
        Ok(o) if o.status.success() => serde_json::from_slice::<Value>(&o.stdout)
            .map_err(|e| format!("bench-child output: {e}")),
        Ok(o) => Err(format!(
            "bench-child failed ({}): {}",
            o.status,
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("bench-child: {e}")),
    };
    match parsed {
        Ok(mut v) => {
            v["status"] = json!("ok");
            v
        }
        Err(reason) => json!({"status": "failed", "reason": reason}),
    }
}

/// Write (or reuse) the history of `family` with about `ops` operations.
/// Returns the path and the generation time when it was written now.
fn history_file(data: &Path, family: &'static str, ops: u64) -> Result<(PathBuf, Option<f64>)> {
    std::fs::create_dir_all(data)?;
    let p = data.join(format!("{family}-{ops}-v{HISTORY_VERSION}.jsonl"));
    if p.exists() {
        return Ok((p, None));
    }
    let t0 = Instant::now();
    let w = crate::workload::Workload::parse(family)?;
    let h = crate::serial::history(w.family, 1, ops / 2);
    std::fs::write(&p, write_history(&h))?;
    Ok((p, Some(t0.elapsed().as_secs_f64())))
}

impl<'a> Runner<'a> {
    /// A runner with this load source and sleeper for the guard.
    pub fn new(c: &'a BenchCli, src: &'a mut dyn LoadSource, sleep: &'a mut dyn Sleeper) -> Self {
        Runner {
            c,
            src,
            sleep,
            gave_up: BTreeMap::new(),
            elle: tools::elle_parts(),
        }
    }

    /// Where Elle comes from, or why it is not run.
    pub fn elle_note(&self) -> String {
        match &self.elle {
            Ok((java, jar)) => format!(
                "{} -Xmx{} -jar {}",
                java.display(),
                self.c.elle_heap,
                jar.display()
            ),
            Err(e) => e.clone(),
        }
    }

    /// Run `f` once the guard lets it start, with the host record.
    fn guarded(&mut self, f: &mut dyn FnMut() -> Value) -> Value {
        let gate = self.c.guard().wait(&mut *self.src, &mut *self.sleep);
        let start = host::snapshot();
        if let super::guard::Gate::Aborted { reason, .. } = &gate {
            eprintln!("bench: run aborted: {reason}");
            return json!({"status": "aborted", "reason": reason, "guard": gate.to_json(),
                          "host": host::run_record(&start, start.load1)});
        }
        let mut v = f();
        v["guard"] = gate.to_json();
        v["host"] = host::run_record(&start, host::load1());
        v
    }

    /// Runs of one external tool on `edn`.
    fn tool_runs(&mut self, tool: &'static str, edn: &Path, ops: u64) -> Vec<Value> {
        let scratch = self.c.data.clone();
        let (timeout, adya) = match tool {
            "adya" => (self.c.adya_timeout, tools::adya_bin()),
            _ => (self.c.elle_timeout, None),
        };
        let timeout = Duration::from_secs(timeout);
        let heap = self.c.elle_heap.clone();
        let elle = self.elle.clone().ok();
        let mut out = Vec::new();
        for _ in 0..self.c.runs {
            if let Some(why) = self.gave_up.get(tool) {
                out.push(json!({"status": "skipped", "reason": why}));
                continue;
            }
            let mut cmd = match (tool, &adya, &elle) {
                ("adya", Some(bin), _) => tools::adya_cmd(bin, edn),
                ("elle", _, Some((java, jar))) => tools::elle_cmd(java, jar, &heap, edn),
                _ => return out,
            };
            let judge = if tool == "adya" {
                tools::adya_judge
            } else {
                tools::elle_judge
            };
            let mut end: Option<Outcome> = None;
            let v = self.guarded(&mut || {
                let o = tools::run_timed(&mut cmd, &scratch, timeout, &judge);
                let j = o.to_json();
                end = Some(o);
                j
            });
            if let Some(o) = end.filter(Outcome::gives_up) {
                let why = format!("{tool} ended with {} at {ops} operations", o.label());
                self.gave_up.insert(tool, why);
            }
            out.push(v);
        }
        out
    }

    /// Measure one family and size.
    pub fn row(&mut self, family: &'static str, size: u64) -> Result<Value> {
        let (file, generated) = history_file(&self.c.data, family, size)?;
        let file_bytes = std::fs::metadata(&file)?.len();
        let mut runs = Vec::new();
        for _ in 0..self.c.runs {
            runs.push(self.guarded(&mut || measure(&file)));
        }
        let ops = ok(&runs)
            .first()
            .and_then(|v| v["ops"].as_u64())
            .unwrap_or_else(|| count_ops(&file));
        let mut v = json!({"family": family, "size": size, "ops": ops,
                           "file": file.display().to_string(), "file_bytes": file_bytes,
                           "generate_seconds": generated});
        if let (Value::Object(m), Value::Object(s)) = (&mut v, anomaly_stats(&runs, ops)) {
            m.extend(s);
        }
        v["anomaly_runs"] = json!(runs);
        if family == "d" {
            self.external(&mut v, &file, size, ops)?;
        }
        Ok(v)
    }

    fn external(&mut self, v: &mut Value, file: &Path, size: u64, ops: u64) -> Result<()> {
        let edn = self.c.data.join(format!("d-{size}-v{HISTORY_VERSION}.edn"));
        if !edn.exists() {
            let h = crate::convert_cmd::load_unbounded(file)?;
            std::fs::write(&edn, crate::convert_cmd::item_edn(&h)?)?;
        }
        if tools::adya_bin().is_none() {
            v["adya_note"] =
                json!("not run: adya not installed (ANOMALY_ADYA_BIN or ~/.cargo/bin/adya)");
        }
        v["elle_note"] = json!(self.elle_note());
        for tool in ["adya", "elle"] {
            let runs = self.tool_runs(tool, &edn, ops);
            let secs: Vec<f64> = ok(&runs)
                .iter()
                .filter_map(|r| r["seconds"].as_f64())
                .collect();
            let unfinished = runs.iter().filter(|r| r["status"] != "ok").count();
            v[format!("{tool}_seconds")] = stats(&secs);
            v[format!("{tool}_unfinished")] = json!(unfinished);
            v[format!("{tool}_runs")] = json!(runs);
        }
        Ok(())
    }
}

/// Operations in a history file (lines after the header), for rows whose
/// runs were all aborted.
fn count_ops(file: &Path) -> u64 {
    std::fs::read_to_string(file).map_or(0, |s| s.lines().count().saturating_sub(1) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_and_floor() {
        let v = json!({"read_seconds": 1.0, "check_seconds": 2.0, "stages": {"parse": 0.5}});
        assert!((floor(&v) - 1.5).abs() < 1e-9);
        assert!((total(&v) - 3.0).abs() < 1e-9);
        assert_eq!(stats(&[]), Value::Null);
        assert_eq!(stats(&[3.0, 1.0, 2.0])["median"], 2.0);
        assert_eq!(stats(&[3.0, 1.0, 2.0, 4.0])["median"], 2.0);
        let runs = vec![
            json!({"status": "ok", "read_seconds": 1.0, "check_seconds": 1.0,
                   "stages": {"parse": 1.0, "scc": 0.25}, "stage_order": ["parse", "scc"],
                   "vm_hwm_bytes": 100.0}),
            json!({"status": "aborted"}),
        ];
        let s = anomaly_stats(&runs, 10);
        assert_eq!(s["stages"]["scc"]["median"], 0.25);
        assert_eq!(s["total_over_floor"]["median"], 1.0);
        assert_eq!(s["peak_bytes_per_op"]["median"], 10.0);
        assert_eq!(s["total_seconds"]["n"], 1);
        assert!(summary(&json!({"family": "d", "size": 1})).starts_with("d 1:"));
    }

    #[test]
    fn history_files_are_cached() {
        let dir = std::env::temp_dir().join(format!("anomaly-bench-row-{}", std::process::id()));
        let (p, t) = history_file(&dir, "a", 200).unwrap();
        assert!(t.is_some() && count_ops(&p) >= 200);
        assert!(
            p.display()
                .to_string()
                .ends_with(&format!("a-200-v{HISTORY_VERSION}.jsonl"))
        );
        assert_eq!(history_file(&dir, "a", 200).unwrap().1, None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
