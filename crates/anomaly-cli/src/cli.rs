//! Command-line syntax.

use crate::run_cmd::{self, RunArgs};
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "anomaly",
    version,
    about = "Black-box transactional isolation checker"
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

/// `anomaly check`.
#[derive(Args)]
pub struct CheckArgs {
    /// History: Anomaly JSONL, or an Elle list-append history (`.edn`, or
    /// elle-cli `.json`).
    pub file: PathBuf,
    /// Model to report on; repeat for several (default: all).
    #[arg(long = "model")]
    pub models: Vec<String>,
    /// Print the JSON report.
    #[arg(long)]
    pub json: bool,
    /// Cycle-search budget in milliseconds.
    #[arg(long)]
    pub budget_ms: Option<u64>,
    /// Read a file of any size and length. Only for histories you produced:
    /// the default limits protect against untrusted input.
    #[arg(long)]
    pub no_size_limit: bool,
}

/// `anomaly run`.
#[derive(Args)]
pub struct RunCli {
    /// Target (postgres, neon, sqlite, turso, turso-mvcc, turso-child,
    /// turso-mvcc-child, turso-cloud, d1, do).
    #[arg(long)]
    pub target: String,
    /// Workload family: a, b, c, d, e (E over A) or e-d (E over D).
    #[arg(long)]
    pub workload: String,
    /// Workload profile: random, or skew (families a and c: predicate
    /// write skew on hot groups; run it with 8 to 16 processes).
    #[arg(long, default_value = "random")]
    pub profile: String,
    /// Seed.
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// Duration: seconds, or with an `s` or `m` suffix.
    #[arg(long, default_value = "10s")]
    pub duration: String,
    /// Fault profiles, comma-separated: none, timeout, retry, hop,
    /// reset, delay, drop, terminate, restart, kill.
    #[arg(long, default_value = "none")]
    pub faults: String,
    /// Isolation level: rc, rr, si, ser (default: the strongest the
    /// target supports).
    #[arg(long)]
    pub level: Option<String>,
    /// Client processes.
    #[arg(long, default_value_t = 4)]
    pub processes: u32,
    /// Stop after this many transactions.
    #[arg(long)]
    pub max_txns: Option<u64>,
    /// Keep the workload tables after a local run.
    #[arg(long)]
    pub keep_tables: bool,
    /// Drop the `attr` index (the header then lists no indexed table).
    #[arg(long)]
    pub unindexed: bool,
}

impl RunCli {
    /// Parsed arguments.
    pub fn into_args(self, runs_dir: PathBuf) -> anyhow::Result<RunArgs> {
        Ok(RunArgs {
            target: self.target,
            workload: self.workload,
            profile: crate::workload::parse_profile(&self.profile)?,
            seed: self.seed,
            duration: run_cmd::parse_duration(&self.duration)?,
            faults: run_cmd::parse_faults(&self.faults)?,
            level: self
                .level
                .as_deref()
                .map(run_cmd::parse_level)
                .transpose()?,
            processes: self.processes,
            max_txns: self.max_txns,
            keep_tables: self.keep_tables,
            unindexed: self.unindexed,
            runs_dir,
            budget_dir: anomaly_runner::ledger::user_budget_dir()?,
        })
    }
}

#[derive(Subcommand)]
pub enum Cmd {
    /// Check a history file.
    Check(CheckArgs),
    /// Explain one anomaly of a report.
    Explain {
        /// Report (JSON) written by `check --json`.
        report: PathBuf,
        /// Anomaly id.
        id: u32,
    },
    /// Run a workload against a target and record a history.
    Run(RunCli),
    /// Create the workload tables and the sentinel on a target.
    Init {
        /// Target.
        #[arg(long)]
        target: String,
    },
    /// Convert a history for an external checker.
    Convert {
        /// History (JSONL).
        file: PathBuf,
        /// Format: elle (EDN of the item projection, read by Elle and
        /// adya) or register (plain text of the register projection).
        #[arg(long, default_value = "elle")]
        to: String,
        /// Output file (default: standard output).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Soundness comparison of the checker against the brute-force oracle.
    Enumerate {
        /// Bounds preset: tiny, deletes, small or wide.
        #[arg(long, default_value = "tiny")]
        preset: String,
        /// Use this many random adversarial histories (seeds 0..N) instead.
        #[arg(long)]
        random: Option<u64>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Completeness breakdown: what the checker misses that the oracle
    /// rules out, by witness class and cause, per gate set (JSON).
    Completeness {
        /// Sets, comma-separated (default: tiny, deletes, small, wide,
        /// random, syn2x2s, syn3x1s, refdb).
        #[arg(long, value_delimiter = ',')]
        sets: Vec<String>,
        /// Random histories (seeds 0..N) in the `random` set.
        #[arg(long, default_value_t = 20_000)]
        random: u64,
        /// Threads.
        #[arg(long, default_value_t = 2)]
        threads: usize,
    },
    /// Planted-bug table: reference-engine runs with each mutation, checked
    /// by Anomaly, adya and Elle, with unmutated controls.
    Plant {
        /// Seeds per configuration (0..K).
        #[arg(long, default_value_t = 20)]
        seeds: u64,
        /// Transactions per run.
        #[arg(long, default_value_t = 200)]
        budget: u64,
        /// Output directory.
        #[arg(long, default_value = "evidence/planted")]
        out: PathBuf,
        /// Worker threads.
        #[arg(long, default_value_t = 3)]
        jobs: usize,
        /// Only these bug codes, comma-separated (for example B1,P1).
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// Print the JSON results.
        #[arg(long)]
        json: bool,
    },
    /// Field experiments on local targets.
    #[command(subcommand)]
    Experiment(Experiment),
    /// Anomaly against adya and Elle on family D histories, per model.
    Differential {
        /// Reference-engine histories (the five levels in turn, seed =
        /// index).
        #[arg(long, default_value_t = 500)]
        count: u64,
        /// Smallest engine history, in operations.
        #[arg(long, default_value_t = 10)]
        min_ops: u64,
        /// Largest engine history, in operations.
        #[arg(long, default_value_t = 5000)]
        max_ops: u64,
        /// Worker threads (each runs its own Elle JVM).
        #[arg(long, default_value_t = 2)]
        jobs: usize,
        /// Seconds before an Elle check is abandoned (recorded as timeout).
        #[arg(long, default_value_t = 300)]
        elle_timeout: u64,
        /// Elle JVM heap limit (`-Xmx`).
        #[arg(long, default_value = "1g")]
        elle_heap: String,
        /// Elle's `--cycle-search-timeout` per strongly connected component,
        /// in milliseconds (elle-cli's default, 1000; a search that runs out
        /// gives `unknown`, recorded as such).
        #[arg(long, default_value_t = 1000)]
        elle_cycle_search_ms: u64,
        /// Output directory.
        #[arg(long, default_value = "evidence/differential")]
        out: PathBuf,
        /// Results file name inside the output directory.
        #[arg(long, default_value = "results.json")]
        name: String,
        /// Leave the per-history list out of the results file.
        #[arg(long)]
        brief: bool,
        /// Run Elle once per model instead of once per group of models that
        /// share a dependency graph (verdicts derived by Elle's own rule;
        /// ADR 0025).
        #[arg(long)]
        elle_per_model: bool,
        /// Also run Elle once per model on the first this many engine
        /// histories, and record agreement with the derived verdicts.
        #[arg(long, default_value_t = 0)]
        elle_crosscheck: u64,
        /// Do not run Elle on this source's histories (repeat for several;
        /// for example `refdb-ru`). Their Elle verdicts are `not-run`.
        #[arg(long)]
        elle_skip: Vec<String>,
        /// Extra family D history files (for example local PostgreSQL runs).
        histories: Vec<PathBuf>,
    },
    /// elle-cli's own list-append test histories, checked by Anomaly's
    /// importer and checker and by the pinned elle-cli, against the results
    /// elle-cli's test suite expects.
    ElleReference {
        /// elle-cli's `test/test-data` directory (default: the source tree
        /// `tools/oracles/install-elle.sh` keeps).
        #[arg(long)]
        corpus: Option<PathBuf>,
        /// Output JSON file.
        #[arg(long, default_value = "evidence/oracles/elle-reference.json")]
        out: PathBuf,
        /// Seconds before an elle-cli run is abandoned.
        #[arg(long, default_value_t = 20)]
        timeout: u64,
    },
    /// Checker cost against a measured floor, and adya on the same files.
    Bench {
        /// Sizes in history operations, comma-separated.
        #[arg(
            long,
            value_delimiter = ',',
            default_value = "1000,10000,100000,1000000"
        )]
        sizes: Vec<u64>,
        /// Runs per measurement.
        #[arg(long, default_value_t = 5)]
        runs: usize,
        /// Families, comma-separated, from a, c and d.
        #[arg(long, value_delimiter = ',', default_value = "a,c,d")]
        families: Vec<String>,
        /// History cache directory.
        #[arg(long, default_value = "bench/data")]
        data: PathBuf,
        /// Raw JSON output.
        #[arg(long, default_value = "evidence/bench/bench.json")]
        out: PathBuf,
        /// Seconds before an adya run is abandoned.
        #[arg(long, default_value_t = 900)]
        adya_timeout: u64,
    },
    /// Time one Elle check of a history's item projection (JSON on stdout).
    #[command(hide = true)]
    ElleTime {
        /// History (JSONL).
        file: PathBuf,
        /// Consistency model.
        #[arg(long, default_value = "serializable")]
        model: String,
        /// Start a new JVM for this check (start-up included in the time).
        #[arg(long)]
        cold: bool,
    },
    /// One benchmark measurement in a fresh process (JSON on stdout).
    #[command(hide = true)]
    BenchChild { file: PathBuf },
    /// Curated explorer scenarios from real histories.
    Scenarios {
        /// Output directory.
        #[arg(long, default_value = "web/public/data/scenarios")]
        out: PathBuf,
        /// A C2 history with predicate G2 on PostgreSQL REPEATABLE READ.
        #[arg(long)]
        pg: Option<PathBuf>,
    },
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

/// `anomaly experiment`.
#[derive(Subcommand)]
pub enum Experiment {
    /// Families A and C on local PostgreSQL at RC, RR and SER, with and
    /// without the attr index, for the random and the skew profile,
    /// checked by Anomaly, adya and Elle.
    C2 {
        /// Seeds per profile, family, level and index variant.
        #[arg(long, default_value_t = 20)]
        seeds: u64,
        /// Profiles, comma-separated: random, skew.
        #[arg(long = "profile", value_delimiter = ',', default_value = "random,skew")]
        profiles: Vec<String>,
        /// Client processes for the skew profile (8 to 16 recommended).
        #[arg(long, default_value_t = 12)]
        skew_processes: u32,
        /// Wall time per run.
        #[arg(long, default_value = "20s")]
        duration: String,
        /// Transaction cap per run.
        #[arg(long, default_value_t = 300)]
        max_txns: u64,
        /// Client processes.
        #[arg(long, default_value_t = 4)]
        processes: u32,
        /// Output directory.
        #[arg(long, default_value = "evidence/c2")]
        out: PathBuf,
    },
    /// Local embedded and in-process targets at their default level.
    Local {
        /// Targets, comma-separated.
        #[arg(long, value_delimiter = ',', default_value = "sqlite,turso,turso-mvcc")]
        targets: Vec<String>,
        /// Workloads, comma-separated.
        #[arg(long, value_delimiter = ',', default_value = "b,c,d,e-d")]
        workloads: Vec<String>,
        /// Seeds per configuration.
        #[arg(long, default_value_t = 3)]
        seeds: u64,
        /// Wall time per run.
        #[arg(long, default_value = "20s")]
        duration: String,
        /// Transaction cap per run.
        #[arg(long, default_value_t = 300)]
        max_txns: u64,
        /// Output directory.
        #[arg(long, default_value = "evidence/local")]
        out: PathBuf,
    },
}
