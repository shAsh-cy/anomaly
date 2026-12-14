//! A run: refusals, retention, table setup, processes, nemesis, cleanup
//! and `run.json`.

use crate::clock::UtcStamp;
use crate::error::RunnerError;
use crate::fault::{FaultEvent, FaultPlan, Nemesis};
use crate::ledger::{CostModel, Ledger, Pacer};
use crate::recorder::{OpCounts, Recorder};
use crate::retention::{Retention, prune};
use crate::source::TxnSource;
use crate::worker::{Budgeting, Ctx, nemesis_loop, run_process};
use anomaly_history::Header;
use anomaly_history::rng::SplitMix64;
use anomaly_target::{Budget, Isolation, Target, TargetError, Usage};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// Everything a run needs besides the target and the source.
#[derive(Debug, Clone)]
pub struct RunConfig {
    /// History header: workload, tables, indexed tables, label, seed.
    pub header: Header,
    /// Isolation level for every transaction.
    pub level: Isolation,
    /// Client processes, one session each.
    pub processes: u32,
    /// Wall-time limit.
    pub duration: Duration,
    /// Transaction limit, if any.
    pub max_txns: Option<u64>,
    /// Client timeout per transaction; past it the transaction is
    /// abandoned and recorded `info`.
    pub txn_timeout: Duration,
    /// Faults.
    pub faults: FaultPlan,
    /// Directory holding run directories.
    pub runs_dir: PathBuf,
    /// Directory holding the budget ledgers and their locks; one per user
    /// in normal use (`crate::ledger::user_budget_dir`).
    pub budget_dir: PathBuf,
    /// Repository root, for the `.env` check.
    pub repo_root: PathBuf,
    /// Retention limits.
    pub retention: Retention,
    /// Usage estimates for hosted targets.
    pub cost: CostModel,
    /// Keep the workload tables after a local run (hosted runs always
    /// drop them).
    pub keep_tables: bool,
}

/// Result of a finished run.
#[derive(Debug, Clone)]
pub struct RunSummary {
    /// Run directory.
    pub dir: PathBuf,
    /// `history.jsonl`.
    pub history: PathBuf,
    /// Operation counts.
    pub counts: OpCounts,
    /// Why the run stopped.
    pub stop_reason: String,
    /// Usage charged to this run, for hosted targets.
    pub usage: Option<Usage>,
    /// Faults injected.
    pub faults: Vec<FaultEvent>,
}

#[derive(Serialize)]
struct BudgetLog<'a> {
    period: &'a str,
    limits: &'a Budget,
    run: &'a Usage,
    period_total: &'a Usage,
}

#[derive(Serialize)]
struct RunMeta<'a> {
    target: &'a str,
    label: &'a str,
    workload: anomaly_history::Family,
    seed: u64,
    level: Isolation,
    processes: u32,
    started_at: String,
    elapsed_ms: u64,
    history: &'a str,
    counts: OpCounts,
    stop_reason: &'a str,
    fault_plan: &'a FaultPlan,
    faults: &'a [FaultEvent],
    budget: Option<BudgetLog<'a>>,
    removed_by_retention: Vec<String>,
}

fn unique_dir(runs: &Path, stamp: &UtcStamp, target: &str) -> Result<PathBuf, RunnerError> {
    for n in 0..1000 {
        let name = if n == 0 {
            format!("{}-{target}", stamp.compact())
        } else {
            format!("{}-{target}-{n}", stamp.compact())
        };
        let p = runs.join(name);
        match std::fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(RunnerError::Io(format!("{}: {e}", p.display()))),
        }
    }
    Err(RunnerError::Io("no free run directory name".into()))
}

/// Checks that need no files: `.env`, level, sentinel, hosted budget.
async fn refuse(target: &dyn Target, cfg: &RunConfig) -> Result<(), RunnerError> {
    if crate::preflight::env_tracked(&cfg.repo_root) {
        return Err(RunnerError::EnvTracked);
    }
    let caps = target.capabilities();
    if !caps.levels.contains(&cfg.level) {
        return Err(RunnerError::Unsupported(format!(
            "isolation level {:?} on {}",
            cfg.level,
            target.name()
        )));
    }
    if caps.hosted && target.budget().is_none() {
        return Err(RunnerError::Budget("hosted target without a budget".into()));
    }
    if !target.has_sentinel().await? {
        return Err(RunnerError::NoSentinel);
    }
    Ok(())
}

/// Requests charged per run for table setup and cleanup.
const CLEANUP_REQUESTS: u64 = 2;

fn open_ledger(
    target: &dyn Target,
    cfg: &RunConfig,
    now: &UtcStamp,
    run: &str,
) -> Result<Option<Budgeting>, RunnerError> {
    let Some(budget) = target.budget() else {
        return Ok(None);
    };
    let mut ledger = Ledger::open(&cfg.budget_dir, target.name(), budget, now, run)?;
    if let Some(axis) = ledger.exhausted() {
        return Err(RunnerError::Budget(format!(
            "{axis} budget for {} is spent",
            ledger.key()
        )));
    }
    // The teardown requests at the start and end of the run are reserved
    // up front; the rows cleanup deletes are reserved with each insert.
    ledger
        .try_charge(&Usage {
            requests: CLEANUP_REQUESTS,
            ..Usage::default()
        })
        .map_err(RunnerError::Budget)?;
    Ok(Some(Budgeting {
        ledger,
        cost: cfg.cost.clone(),
        compute_charged: 0,
        started: Instant::now(),
    }))
}

/// Run `source` against `target`. Refuses to start when `.env` is
/// tracked, the sentinel is missing, the level is unsupported or the
/// period's budget is spent.
pub async fn run<S: TxnSource + 'static>(
    target: Arc<dyn Target>,
    source: S,
    cfg: RunConfig,
    nemesis: Option<Arc<dyn Nemesis>>,
) -> Result<RunSummary, RunnerError> {
    refuse(&*target, &cfg).await?;
    let now = UtcStamp::now();
    std::fs::create_dir_all(&cfg.runs_dir).map_err(|e| RunnerError::Io(e.to_string()))?;
    let removed = prune(&cfg.runs_dir, cfg.retention)?;
    let dir = unique_dir(&cfg.runs_dir, &now, target.name())?;
    let run_name = dir
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let budget = open_ledger(&*target, &cfg, &now, &run_name)?;
    let tables = cfg.header.tables.clone();
    match target.teardown(&tables).await {
        // Targets without DDL (the Worker) keep their tables.
        Ok(()) | Err(TargetError::Unsupported(_)) => {}
        Err(e) => return Err(e.into()),
    }
    target.init(&tables).await?;
    let history = dir.join("history.jsonl");
    let rec = Recorder::create(&history, &cfg.header)?;
    let pacer = target.budget().and_then(|b| Pacer::new(b.max_tps));
    let (stop, _) = watch::channel(false);
    let ctx = Arc::new(Ctx {
        target: Arc::clone(&target),
        source: Mutex::new(source),
        rec,
        deadline: Instant::now() + cfg.duration,
        stop,
        reason: Mutex::new(None),
        fatal: Mutex::new(None),
        started: AtomicU64::new(0),
        next_session: AtomicU32::new(cfg.processes),
        budget: budget.map(Mutex::new),
        pacer,
        rng: Mutex::new(SplitMix64::new(cfg.header.seed)),
        cfg,
    });
    let t0 = Instant::now();
    let faults = drive(&ctx, nemesis).await;
    let elapsed = t0.elapsed();
    finish(&ctx, &dir, &now, elapsed, faults, removed).await
}

async fn drive<S: TxnSource + 'static>(
    ctx: &Arc<Ctx<S>>,
    nemesis: Option<Arc<dyn Nemesis>>,
) -> Vec<FaultEvent> {
    let nem = nemesis.map(|n| tokio::spawn(nemesis_loop(Arc::clone(ctx), n)));
    let mut set = tokio::task::JoinSet::new();
    for w in 0..ctx.cfg.processes.max(1) {
        set.spawn(run_process(Arc::clone(ctx), w));
    }
    while set.join_next().await.is_some() {}
    ctx.halt("all processes finished");
    match nem {
        Some(h) => h.await.unwrap_or_default(),
        None => Vec::new(),
    }
}

async fn finish<S: TxnSource>(
    ctx: &Ctx<S>,
    dir: &Path,
    now: &UtcStamp,
    elapsed: Duration,
    faults: Vec<FaultEvent>,
    removed: Vec<PathBuf>,
) -> Result<RunSummary, RunnerError> {
    let counts = ctx.rec.finish()?;
    let hosted = ctx.target.capabilities().hosted;
    let mut cleanup_err = None;
    if (hosted || !ctx.cfg.keep_tables)
        && let Err(e) = ctx.target.teardown(&ctx.cfg.header.tables).await
        && !matches!(e, TargetError::Unsupported(_))
    {
        cleanup_err = Some(e);
    }
    let usage = match &ctx.budget {
        Some(b) => {
            let mut g = b
                .lock()
                .map_err(|_| RunnerError::Io("budget state poisoned".into()))?;
            // Rows and requests for cleanup were reserved; only compute
            // accrued since the last transaction is charged here.
            let total = g.cost.compute(elapsed + g.cost.idle_tail);
            let compute = total.saturating_sub(g.compute_charged);
            g.compute_charged = total;
            g.ledger.charge(&Usage {
                milli_cu_hours: compute,
                ..Usage::default()
            });
            g.ledger.persist()?;
            Some((
                g.ledger.key().to_string(),
                g.ledger.run_usage().clone(),
                g.ledger.usage().clone(),
            ))
        }
        None => None,
    };
    let reason = ctx
        .reason
        .lock()
        .ok()
        .and_then(|r| r.clone())
        .unwrap_or_default();
    let meta = RunMeta {
        target: ctx.target.name(),
        label: &ctx.cfg.header.target,
        workload: ctx.cfg.header.workload,
        seed: ctx.cfg.header.seed,
        level: ctx.cfg.level,
        processes: ctx.cfg.processes,
        started_at: now.rfc3339(),
        elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        history: "history.jsonl",
        counts,
        stop_reason: &reason,
        fault_plan: &ctx.cfg.faults,
        faults: &faults,
        budget: match (&usage, ctx.target.budget()) {
            (Some((k, run, total)), Some(b)) => Some(BudgetLog {
                period: k,
                limits: b,
                run,
                period_total: total,
            }),
            _ => None,
        },
        removed_by_retention: removed.iter().map(|p| p.display().to_string()).collect(),
    };
    let text = serde_json::to_string_pretty(&meta).map_err(|e| RunnerError::Io(e.to_string()))?;
    std::fs::write(dir.join("run.json"), text).map_err(|e| RunnerError::Io(e.to_string()))?;
    if let Some(msg) = ctx.fatal.lock().ok().and_then(|f| f.clone()) {
        return Err(RunnerError::Unsupported(msg));
    }
    if let Some(e) = cleanup_err {
        return Err(e.into());
    }
    Ok(RunSummary {
        dir: dir.to_path_buf(),
        history: dir.join("history.jsonl"),
        counts,
        stop_reason: reason,
        usage: usage.map(|u| u.1),
        faults,
    })
}
