//! `anomaly bench`: checker cost against a measured floor, and adya and
//! Elle on the same family D files (ADR 0031).
//!
//! Histories are serial executions of the generated workloads of families
//! A, C and D (`serial.rs`), written once under the data directory
//! (deterministic; not committed). Each Anomaly measurement runs in a
//! fresh child process (`anomaly bench-child`), which reports:
//!
//! - `read`: reading and parsing the JSONL file into a `History`;
//! - every checker stage timing (`Report.timings`);
//! - peak resident memory (`VmHWM` from `/proc/self/status`).
//!
//! The floor is `read` plus the checker's `parse` stage. Before every
//! measured run the quiet-host guard waits for the 1-minute load average
//! to fall below a threshold, or aborts that run (`bench/guard.rs`); each
//! run records the load at its start and end, the CPU count and memory.

mod guard;
mod host;
mod row;
mod tools;

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::{Limits, read_history};
use anyhow::{Context, Result};
pub use guard::Guard;
use guard::{LoadSource, ProcLoad, RealSleep, Sleeper};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Families `anomaly bench` can measure.
pub const FAMILIES: [&str; 3] = ["a", "c", "d"];

/// `anomaly bench` options.
#[derive(Debug, Clone, clap::Args)]
pub struct BenchCli {
    /// Sizes in history operations, comma-separated.
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "1000,10000,100000,1000000"
    )]
    pub sizes: Vec<u64>,
    /// Runs per measurement.
    #[arg(long, default_value_t = 5)]
    pub runs: usize,
    /// Families, comma-separated, from a, c and d.
    #[arg(long, value_delimiter = ',', default_value = "a,c,d")]
    pub families: Vec<String>,
    /// History cache directory.
    #[arg(long, default_value = "bench/data")]
    pub data: PathBuf,
    /// Raw JSON output.
    #[arg(long, default_value = "evidence/bench/bench.json")]
    pub out: PathBuf,
    /// Seconds before an adya run is abandoned.
    #[arg(long, default_value_t = 900)]
    pub adya_timeout: u64,
    /// Seconds before an Elle run is abandoned.
    #[arg(long, default_value_t = 900)]
    pub elle_timeout: u64,
    /// JVM heap limit for Elle (`-Xmx`).
    #[arg(long, default_value = "4g")]
    pub elle_heap: String,
    /// A run starts only when the 1-minute load average is below this.
    #[arg(long, default_value_t = 1.0)]
    pub max_load: f64,
    /// Seconds to wait for a quiet host before a run is aborted.
    #[arg(long, default_value_t = 600)]
    pub max_wait: u64,
    /// Disable the quiet-host guard and mark the results as a smoke run.
    #[arg(long)]
    pub smoke: bool,
}

impl BenchCli {
    /// The command line that reproduces this run, for the file header.
    pub fn command(&self) -> String {
        let j = |v: &[u64]| v.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
        let mut c = format!(
            "anomaly bench --sizes {} --runs {} --families {} --data {} --out {} \
             --adya-timeout {} --elle-timeout {} --elle-heap {} --max-load {} --max-wait {}",
            j(&self.sizes),
            self.runs,
            self.families.join(","),
            self.data.display(),
            self.out.display(),
            self.adya_timeout,
            self.elle_timeout,
            self.elle_heap,
            self.max_load,
            self.max_wait
        );
        if self.smoke {
            c.push_str(" --smoke");
        }
        c
    }

    /// The guard these options ask for.
    pub fn guard(&self) -> Guard {
        Guard {
            enabled: !self.smoke,
            max_load: self.max_load,
            max_wait: Duration::from_secs(self.max_wait),
            ..Guard::default()
        }
    }
}

/// `anomaly bench`.
pub fn run(c: &BenchCli) -> Result<i32> {
    if let Some(f) = c.families.iter().find(|f| !FAMILIES.contains(&f.as_str())) {
        anyhow::bail!("unknown bench family {f:?} (expected a, c or d)");
    }
    if !(c.max_load.is_finite() && c.max_load > 0.0) {
        anyhow::bail!("--max-load must be a positive number");
    }
    bench(c, &mut ProcLoad, &mut RealSleep)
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
    let order: Vec<&str> = r.timings.iter().map(|t| t.stage.as_str()).collect();
    let stages: serde_json::Map<String, Value> = r
        .timings
        .iter()
        .map(|t| {
            #[allow(clippy::cast_precision_loss)] // nanoseconds well below 2^52
            let s = t.nanos as f64 / 1e9;
            (t.stage.clone(), json!(s))
        })
        .collect();
    let inconsistent = r
        .models
        .iter()
        .filter(|m| m.verdict == anomaly_history::Verdict::Inconsistent)
        .count();
    let v = json!({"ops": h.ops.len(), "read_seconds": read, "check_seconds": total,
                   "stages": stages, "stage_order": order, "vm_hwm_bytes": host::vm_hwm(),
                   "inconsistent_models": inconsistent});
    println!("{v}");
    Ok(0)
}

/// Run every measurement with this load source and sleeper, writing the
/// output file after every family and size so an interrupted run keeps
/// what it measured.
fn bench(c: &BenchCli, src: &mut dyn LoadSource, sleep: &mut dyn Sleeper) -> Result<i32> {
    let mut sizes = c.sizes.clone();
    sizes.sort_unstable();
    sizes.dedup();
    let start = host::snapshot();
    let mut r = row::Runner::new(c, src, sleep);
    let mut rows = Vec::new();
    for &size in &sizes {
        for fam in FAMILIES
            .into_iter()
            .filter(|f| c.families.iter().any(|g| g == f))
        {
            let v = r.row(fam, size)?;
            println!("{}", row::summary(&v));
            rows.push(v);
            write(c, &start, &r, &rows)?;
        }
    }
    write(c, &start, &r, &rows)?;
    Ok(0)
}

fn write(c: &BenchCli, start: &host::Snapshot, r: &row::Runner, rows: &[Value]) -> Result<()> {
    let out = json!({
        "schema": 2,
        "generated_by": c.command(),
        "smoke": c.smoke,
        "guard": c.guard().to_json(),
        "machine": host::machine(start),
        "host": {"cpus": start.cpus, "mem_total_bytes": start.mem_total_bytes},
        "runs": c.runs,
        "adya_timeout_seconds": c.adya_timeout,
        "elle_timeout_seconds": c.elle_timeout,
        "elle_heap": c.elle_heap,
        "elle": r.elle_note(),
        "rows": rows,
    });
    if let Some(d) = c.out.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&c.out, serde_json::to_string_pretty(&out)? + "\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(f64);
    impl LoadSource for Fixed {
        fn load1(&mut self) -> Option<f64> {
            Some(self.0)
        }
    }
    struct NoSleep;
    impl Sleeper for NoSleep {
        fn sleep(&mut self, _: Duration) {}
    }

    fn cli(dir: &Path, smoke: bool) -> BenchCli {
        BenchCli {
            sizes: vec![200],
            runs: 1,
            families: vec!["d".into()],
            data: dir.join("data"),
            out: dir.join("bench.json"),
            adya_timeout: 30,
            elle_timeout: 30,
            elle_heap: "1g".into(),
            max_load: 1.0,
            max_wait: 3,
            smoke,
        }
    }

    /// A loaded host aborts every run, records why, and moves on; the
    /// output file is complete.
    #[test]
    fn loaded_host_aborts_and_records() {
        let dir = std::env::temp_dir().join(format!("anomaly-bench-{}", std::process::id()));
        let c = cli(&dir, false);
        assert!(c.command().contains("--max-load 1 --max-wait 3"));
        bench(&c, &mut Fixed(7.5), &mut NoSleep).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&c.out).unwrap()).unwrap();
        assert_eq!(v["smoke"], false);
        assert_eq!(v["guard"]["max_load"], 1.0);
        let row = &v["rows"][0];
        let run = &row["anomaly_runs"][0];
        assert_eq!(run["status"], "aborted");
        assert!(run["reason"].as_str().unwrap().contains("7.50"));
        assert_eq!(run["guard"]["load1"], 7.5);
        assert_eq!(row["total_seconds"], Value::Null);
        assert!(row["file_bytes"].as_u64().unwrap() > 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_bad_options() {
        let dir = std::env::temp_dir().join("anomaly-bench-bad");
        let mut c = cli(&dir, true);
        c.families = vec!["b".into()];
        assert!(run(&c).is_err());
        c.families = vec!["d".into()];
        c.max_load = 0.0;
        assert!(run(&c).is_err());
        assert!(c.command().ends_with("--smoke"));
        assert!(!c.guard().enabled);
    }
}
