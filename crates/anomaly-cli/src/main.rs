//! The `anomaly` binary. Exit codes: 0 consistent, 1 anomalies, 2 unknown
//! or budget exhausted, 3 error.
#![forbid(unsafe_code)]

mod check_cmd;
mod dotenv;
mod run_cmd;
mod targets;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "anomaly",
    version,
    about = "Black-box transactional isolation checker"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check a history file.
    Check {
        /// History (JSONL).
        file: PathBuf,
        /// Model to report on; repeat for several (default: all).
        #[arg(long = "model")]
        models: Vec<String>,
        /// Print the JSON report.
        #[arg(long)]
        json: bool,
        /// Cycle-search budget in milliseconds.
        #[arg(long)]
        budget_ms: Option<u64>,
    },
    /// Explain one anomaly of a report.
    Explain {
        /// Report (JSON) written by `check --json`.
        report: PathBuf,
        /// Anomaly id.
        id: u32,
    },
    /// Run a workload against a target and record a history.
    Run {
        /// Target (postgres, neon, sqlite, turso, turso-mvcc, turso-child,
        /// turso-mvcc-child, turso-cloud, d1, do).
        #[arg(long)]
        target: String,
        /// Workload family.
        #[arg(long)]
        workload: String,
        /// Seed.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Duration: seconds, or with an `s` or `m` suffix.
        #[arg(long, default_value = "10s")]
        duration: String,
        /// Fault profiles, comma-separated: none, timeout, retry, hop,
        /// reset, delay, drop, terminate, restart, kill.
        #[arg(long, default_value = "none")]
        faults: String,
        /// Isolation level: rc, rr, si, ser (default: the strongest the
        /// target supports).
        #[arg(long)]
        level: Option<String>,
        /// Client processes.
        #[arg(long, default_value_t = 4)]
        processes: u32,
        /// Stop after this many transactions.
        #[arg(long)]
        max_txns: Option<u64>,
        /// Keep the workload tables after a local run.
        #[arg(long)]
        keep_tables: bool,
    },
    /// Create the workload tables and the sentinel on a target.
    Init {
        /// Target.
        #[arg(long)]
        target: String,
    },
    /// Convert Elle histories (not built yet).
    Convert,
    /// Bounded enumeration (not built yet).
    Enumerate,
    /// Planted-bug harness (not built yet).
    Plant,
    /// Benchmarks (not built yet).
    Bench,
    /// Child-process Turso engine speaking JSON lines on stdin and stdout.
    #[command(hide = true)]
    ServeTurso {
        #[arg(long)]
        path: PathBuf,
        #[arg(long, default_value = "default")]
        mode: String,
        #[arg(long)]
        tables: String,
        #[arg(long, default_value = "")]
        indexed: String,
    },
}

fn runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?)
}

fn dispatch(cli: Cli) -> anyhow::Result<i32> {
    let cwd = std::env::current_dir()?;
    let root = dotenv::repo_root(&cwd);
    let bad = dotenv::load(&root);
    if !bad.is_empty() {
        eprintln!("warning: .env lines {bad:?} are malformed and were ignored");
    }
    match cli.cmd {
        Cmd::Check {
            file,
            models,
            json,
            budget_ms,
        } => {
            let r = check_cmd::check_file(&file, &models, budget_ms)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                println!("{}", check_cmd::summary(&r));
            }
            Ok(check_cmd::status(&r) as i32)
        }
        Cmd::Explain { report, id } => {
            let text = check_cmd::read_capped(&report)?;
            let r: anomaly_history::Report = serde_json::from_str(&text)?;
            match check_cmd::explain(&r, id) {
                Some(s) => {
                    print!("{s}");
                    Ok(0)
                }
                None => anyhow::bail!("no anomaly with id {id} in the report"),
            }
        }
        Cmd::Run {
            target,
            workload,
            seed,
            duration,
            faults,
            level,
            processes,
            max_txns,
            keep_tables,
        } => {
            let args = run_cmd::RunArgs {
                target,
                workload,
                seed,
                duration: run_cmd::parse_duration(&duration)?,
                faults: run_cmd::parse_faults(&faults)?,
                level: level.as_deref().map(run_cmd::parse_level).transpose()?,
                processes,
                max_txns,
                keep_tables,
                runs_dir: root.join("runs"),
                budget_dir: anomaly_runner::ledger::user_budget_dir()?,
            };
            runtime()?.block_on(run_cmd::run(args, &root))
        }
        Cmd::Init { target } => runtime()?
            .block_on(run_cmd::init(&target, &root))
            .map(|()| 0),
        Cmd::Convert | Cmd::Enumerate | Cmd::Plant | Cmd::Bench => {
            eprintln!("not built yet");
            Ok(3)
        }
        Cmd::ServeTurso {
            path,
            mode,
            tables,
            indexed,
        } => runtime()?
            .block_on(run_cmd::serve_turso(&path, &mode, &tables, &indexed))
            .map(|()| 0),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match dispatch(cli) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(3)),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(3)
        }
    }
}
