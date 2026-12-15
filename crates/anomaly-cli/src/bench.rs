//! `anomaly bench`: checker cost against a measured floor.
//!
//! Histories are serial executions of the generated workloads of families
//! A, C and D (`serial.rs`), written once under `bench/data/`
//! (deterministic; not committed). The reference engine keeps every
//! version and does not scale to these sizes. Each measurement runs in
//! a fresh child process (`anomaly bench-child`), which reports:
//!
//! - `read`: reading and parsing the JSONL file into a `History`;
//! - the checker's stage timings (`Report.timings`);
//! - peak resident memory (`VmHWM` from `/proc/self/status`).
//!
//! The floor is `read` plus the checker's `parse` stage (pairing
//! transactions, interning rows and tokens): the work any checker of
//! this input must do. Item checking is the whole run on family D as a
//! multiple of the floor; predicate cost is the `predicate-edges` stage on
//! families A and C as a multiple of the floor. adya runs on the item
//! projection of the same family D files (EDN written before timing).

use crate::plant::load_average;
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::{Limits, read_history, write_history};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Options.
#[derive(Debug, Clone)]
pub struct BenchArgs {
    /// Sizes in history operations.
    pub sizes: Vec<u64>,
    /// Runs per measurement.
    pub runs: usize,
    /// Families measured, from `a`, `c` and `d`.
    pub families: Vec<String>,
    /// Where histories are cached.
    pub data: PathBuf,
    /// Output file (raw JSON).
    pub out: PathBuf,
    /// Give up on an adya run after this long.
    pub adya_timeout: Duration,
    /// The command line, for the file header.
    pub command: String,
}

/// Families `anomaly bench` can measure.
pub const FAMILIES: [&str; 3] = ["a", "c", "d"];

/// Peak resident bytes of this process.
pub fn vm_hwm() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// `anomaly bench-child FILE`: one measurement, JSON on stdout.
pub fn child(file: &Path) -> Result<i32> {
    let t0 = Instant::now();
    let text =
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let limits = Limits {
        max_bytes: u64::MAX,
        max_ops: u64::MAX,
        ..Limits::default()
    };
    let h = read_history(&text, &limits)?;
    drop(text);
    let read = t0.elapsed().as_secs_f64();
    let t1 = Instant::now();
    let r = check(&h, &CheckOptions::default());
    let total = t1.elapsed().as_secs_f64();
    let stages: serde_json::Map<String, Value> = r
        .timings
        .iter()
        .map(|t| {
            #[allow(clippy::cast_precision_loss)] // nanoseconds well below 2^52
            let s = t.nanos as f64 / 1e9;
            (t.stage.clone(), json!(s))
        })
        .collect();
    let v = json!({"ops": h.ops.len(), "read_seconds": read, "check_seconds": total,
                   "stages": stages, "vm_hwm_bytes": vm_hwm(),
                   "inconsistent_models": r.models.iter().filter(|m| m.verdict == anomaly_history::Verdict::Inconsistent).count()});
    println!("{v}");
    Ok(0)
}

/// Write (or reuse) the history of `family` with about `ops` operations.
fn history_file(data: &Path, family: &'static str, ops: u64) -> Result<PathBuf> {
    std::fs::create_dir_all(data)?;
    let p = data.join(format!("{family}-{ops}.jsonl"));
    if !p.exists() {
        let w = crate::workload::Workload::parse(family)?;
        let h = crate::serial::history(w.family, 1, ops / 2);
        std::fs::write(&p, write_history(&h))?;
    }
    Ok(p)
}

fn measure(file: &Path) -> Result<Value> {
    let exe = std::env::current_exe()?;
    let o = Command::new(exe).arg("bench-child").arg(file).output()?;
    if !o.status.success() {
        bail!("bench-child failed: {}", String::from_utf8_lossy(&o.stderr));
    }
    Ok(serde_json::from_slice(&o.stdout)?)
}

fn stage(v: &Value, name: &str) -> f64 {
    v["stages"][name].as_f64().unwrap_or(0.0)
}

/// Floor seconds of one measurement.
pub fn floor(v: &Value) -> f64 {
    v["read_seconds"].as_f64().unwrap_or(0.0) + stage(v, "parse")
}

fn adya_once(edn: &Path, timeout: Duration) -> Option<f64> {
    let bin = std::env::var_os("ANOMALY_ADYA_BIN")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo/bin/adya")))?;
    let t0 = Instant::now();
    let mut c = Command::new(bin)
        .args(["check", "--model", "list-append", "-c", "serializable"])
        .arg(edn)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    loop {
        if let Ok(Some(st)) = c.try_wait() {
            let ok = matches!(st.code(), Some(0..=2));
            return ok.then(|| t0.elapsed().as_secs_f64());
        }
        if t0.elapsed() > timeout {
            let _ = c.kill();
            let _ = c.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn stats(xs: &[f64]) -> Value {
    let mut s = xs.to_vec();
    s.sort_by(f64::total_cmp);
    match (s.first(), s.last()) {
        (Some(lo), Some(hi)) => {
            json!({"median": s[(s.len() - 1) / 2], "min": lo, "max": hi, "n": s.len()})
        }
        _ => Value::Null,
    }
}

fn one(a: &BenchArgs, family: &'static str, size: u64) -> Result<Value> {
    let file = history_file(&a.data, family, size)?;
    let mut runs = Vec::new();
    let mut loads = Vec::new();
    let mut failures = Vec::new();
    for _ in 0..a.runs {
        loads.push(load_average());
        match measure(&file) {
            Ok(v) => runs.push(v),
            Err(e) => failures.push(format!("{e:#}")),
        }
    }
    let col = |f: &dyn Fn(&Value) -> f64| stats(&runs.iter().map(f).collect::<Vec<_>>());
    let total = |v: &Value| {
        v["read_seconds"].as_f64().unwrap_or(0.0) + v["check_seconds"].as_f64().unwrap_or(0.0)
    };
    let ops = runs.first().and_then(|v| v["ops"].as_u64()).unwrap_or(0);
    #[allow(clippy::cast_precision_loss)] // operation counts below 2^52
    let per_op = |v: &Value| v["vm_hwm_bytes"].as_f64().unwrap_or(0.0) / (ops.max(1) as f64);
    let mut v = json!({
        "family": family, "size": size, "ops": ops, "file": file.display().to_string(),
        "floor_seconds": col(&floor),
        "total_seconds": col(&total),
        "total_over_floor": col(&|v| total(v) / floor(v).max(1e-9)),
        "predicate_seconds": col(&|v| stage(v, "predicate-edges")),
        "predicate_over_floor": col(&|v| stage(v, "predicate-edges") / floor(v).max(1e-9)),
        "item_seconds": col(&|v| stage(v, "item-edges")),
        "peak_bytes_per_op": col(&per_op),
        "load_average": loads, "failures": failures,
        "runs": runs,
    });
    if family == "d" {
        let edn = a.data.join(format!("d-{size}.edn"));
        if !edn.exists() {
            let h = crate::convert_cmd::load_unbounded(&file)?;
            std::fs::write(&edn, crate::convert_cmd::item_edn(&h)?)?;
        }
        let times: Vec<Option<f64>> = (0..a.runs)
            .map(|_| adya_once(&edn, a.adya_timeout))
            .collect();
        let done: Vec<f64> = times.iter().flatten().copied().collect();
        v["adya_seconds"] = stats(&done);
        v["adya_unfinished"] = json!(times.iter().filter(|t| t.is_none()).count());
    }
    Ok(v)
}

/// `anomaly bench`.
pub fn bench(a: &BenchArgs) -> Result<i32> {
    let mut rows = Vec::new();
    for &size in &a.sizes {
        for fam in FAMILIES
            .into_iter()
            .filter(|f| a.families.iter().any(|g| g == f))
        {
            let v = one(a, fam, size)?;
            println!(
                "{fam} {size}: floor {} s, total/floor {}, predicate/floor {}, adya {}",
                v["floor_seconds"]["median"],
                v["total_over_floor"]["median"],
                v["predicate_over_floor"]["median"],
                v.get("adya_seconds")
                    .map_or("-".to_string(), |x| x["median"].to_string())
            );
            rows.push(v);
        }
    }
    let out = json!({"generated_by": a.command, "machine": machine(), "runs": a.runs,
                     "adya_timeout_seconds": a.adya_timeout.as_secs(), "rows": rows});
    if let Some(d) = a.out.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&a.out, serde_json::to_string_pretty(&out)? + "\n")?;
    Ok(0)
}

/// CPU count and memory of this host.
pub fn machine() -> String {
    let cpus = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    let mem = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map_or(0, |kb| kb / 1024 / 1024);
    format!("{cpus} CPUs, {mem} GiB RAM, shared host")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_bench() {
        let dir = std::env::temp_dir().join(format!("anomaly-bench-{}", std::process::id()));
        let a = BenchArgs {
            sizes: vec![200],
            runs: 1,
            families: vec!["d".into()],
            data: dir.join("data"),
            out: dir.join("bench.json"),
            adya_timeout: Duration::from_secs(30),
            command: "test".into(),
        };
        let f = history_file(&a.data, "d", 200).unwrap();
        assert!(f.exists());
        assert!(vm_hwm().unwrap() > 0);
        assert!(machine().contains("CPUs"));
        let v = json!({"read_seconds": 1.0, "stages": {"parse": 0.5}});
        assert!((floor(&v) - 1.5).abs() < 1e-9);
        assert_eq!(stats(&[]), Value::Null);
        assert_eq!(stats(&[3.0, 1.0, 2.0])["median"], 2.0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
