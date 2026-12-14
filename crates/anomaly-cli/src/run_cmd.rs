//! `anomaly init`, `anomaly run` and the hidden `anomaly serve-turso`.

use crate::check_cmd::{check_file, summary};
use crate::targets::{self, Built};
use anomaly_adapters::Schema;
use anomaly_adapters::pg::{PgCluster, PgTarget, terminate_backends};
use anomaly_adapters::turso::child::TursoChildTarget;
use anomaly_adapters::turso::{TursoMode, proto};
use anomaly_faultproxy::FaultProxy;
use anomaly_history::{Family, HISTORY_VERSION, Header};
use anomaly_runner::{
    Fault, FaultPlan, ListAppendSource, Nemesis, ProxyNemesis, Retention, RunConfig, RunSummary,
    TimeoutFault,
};
use anomaly_target::{BoxFuture, Isolation};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Default workload tables: one without and one with the `attr` index.
pub fn default_schema() -> Result<Schema> {
    let tables = vec!["anomaly_t0".to_string(), "anomaly_t0_ix".to_string()];
    Ok(Schema::new(&tables, &tables[1..])?)
}

/// `anomaly init --target T`.
pub async fn init(target: &str, root: &Path) -> Result<()> {
    let schema = default_schema()?;
    if target == "postgres" && crate::dotenv::var("ANOMALY_PG_URL").is_none() {
        targets::local_cluster(root)?.ensure_running().await?;
    }
    let built = targets::build(target, &schema, root, None).await?;
    built.target.init(schema.tables()).await?;
    println!(
        "initialised {target}: tables {} and the sentinel",
        schema.tables().join(", ")
    );
    Ok(())
}

/// Parse `--level`.
pub fn parse_level(s: &str) -> Result<Isolation> {
    Ok(match s {
        "rc" | "read-committed" => Isolation::ReadCommitted,
        "rr" | "repeatable-read" => Isolation::RepeatableRead,
        "si" | "snapshot" => Isolation::Snapshot,
        "ser" | "serializable" => Isolation::Serializable,
        other => bail!("unknown level {other:?}; expected rc, rr, si or ser"),
    })
}

/// Parse `--duration`: seconds, or a number with `s` or `m`.
pub fn parse_duration(s: &str) -> Result<Duration> {
    let (num, mult) = match s.strip_suffix('m') {
        Some(n) => (n, 60),
        None => (s.strip_suffix('s').unwrap_or(s), 1),
    };
    let n: u64 = num.parse().with_context(|| format!("bad duration {s:?}"))?;
    Ok(Duration::from_secs(n * mult))
}

/// Parse `--faults` (comma-separated profile names).
pub fn parse_faults(s: &str) -> Result<FaultPlan> {
    let mut plan = FaultPlan {
        interval_ms: 1000,
        ..FaultPlan::default()
    };
    for name in s.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        match name {
            "none" => {}
            "timeout" => {
                plan.timeout = Some(TimeoutFault {
                    percent: 10,
                    max_ms: 5,
                });
            }
            "retry" => plan.retries = 2,
            "hop" => plan.hop_every = 5,
            "reset" => plan.nemesis.push(Fault::ProxyReset),
            "delay" => plan.nemesis.push(Fault::ProxyDelay {
                delay_ms: 20,
                hold_ms: 500,
            }),
            "drop" => plan.nemesis.push(Fault::ProxyDrop { hold_ms: 1500 }),
            "terminate" => plan.nemesis.push(Fault::TerminateBackend),
            "restart" => plan.nemesis.push(Fault::RestartDatabase),
            "kill" => plan.nemesis.push(Fault::KillEngine),
            other => bail!("unknown fault profile {other:?}"),
        }
        plan.profile.push(name.to_string());
    }
    Ok(plan)
}

fn needs_proxy(plan: &FaultPlan) -> bool {
    plan.nemesis.iter().any(|f| {
        matches!(
            f,
            Fault::ProxyReset | Fault::ProxyDelay { .. } | Fault::ProxyDrop { .. }
        )
    })
}

/// Side-effect faults for a local run.
struct CliNemesis {
    proxy: Option<ProxyNemesis>,
    pg: Option<(Arc<PgTarget>, Option<PgCluster>)>,
    child: Option<Arc<TursoChildTarget>>,
}

impl Nemesis for CliNemesis {
    fn inject<'a>(&'a self, fault: &'a Fault) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            match (fault, &self.proxy, &self.pg, &self.child) {
                (
                    Fault::ProxyReset | Fault::ProxyDelay { .. } | Fault::ProxyDrop { .. },
                    Some(p),
                    _,
                    _,
                ) => p.inject(fault).await,
                (Fault::TerminateBackend, _, Some((pg, _)), _) => {
                    terminate_backends(pg, "anomaly-run")
                        .await
                        .map(|n| format!("terminated {n} backends"))
                        .map_err(|e| e.to_string())
                }
                (Fault::RestartDatabase, _, Some((_, Some(c))), _) => c
                    .restart_immediate()
                    .await
                    .map(|()| "restarted".to_string())
                    .map_err(|e| e.to_string()),
                (Fault::KillEngine, _, _, Some(child)) => {
                    child.kill_engine().await;
                    Ok("engine killed".into())
                }
                (f, ..) => Err(format!("{f:?} does not apply to this target")),
            }
        })
    }
}

/// Options of `anomaly run`.
pub struct RunArgs {
    /// Target name.
    pub target: String,
    /// Workload family.
    pub workload: String,
    /// Seed.
    pub seed: u64,
    /// Duration.
    pub duration: Duration,
    /// Fault profile.
    pub faults: FaultPlan,
    /// Isolation level.
    pub level: Option<Isolation>,
    /// Client processes.
    pub processes: u32,
    /// Transaction limit.
    pub max_txns: Option<u64>,
    /// Keep tables after a local run.
    pub keep_tables: bool,
    /// Runs directory.
    pub runs_dir: PathBuf,
    /// Budget ledger directory, one per user.
    pub budget_dir: PathBuf,
}

fn family(w: &str) -> Result<Family> {
    match w {
        "d" | "D" | "list-append" => Ok(Family::D),
        // TODO(lead): compose `anomaly-workload` generators for A, B, C and E.
        other => bail!("not built yet: workload {other:?} (the built-in source covers family d)"),
    }
}

/// Local cluster and fault proxy a run needs, if any.
async fn infrastructure(
    args: &RunArgs,
    root: &Path,
) -> Result<(Option<PgCluster>, Option<Arc<FaultProxy>>)> {
    let local = matches!(
        args.target.as_str(),
        "postgres" | "sqlite" | "turso" | "turso-mvcc" | "turso-child" | "turso-mvcc-child"
    );
    if !local && !args.faults.nemesis.is_empty() {
        bail!(
            "side-effect faults are local-only; {} is hosted",
            args.target
        );
    }
    let cluster = if args.target == "postgres" && crate::dotenv::var("ANOMALY_PG_URL").is_none() {
        let c = targets::local_cluster(root)?;
        c.ensure_running().await?;
        Some(c)
    } else {
        None
    };
    if !needs_proxy(&args.faults) {
        return Ok((cluster, None));
    }
    let Some(c) = &cluster else {
        bail!("proxy faults need the local PostgreSQL cluster (--target postgres)")
    };
    let up = format!("127.0.0.1:{}", c.port()).parse()?;
    let proxy = FaultProxy::start("127.0.0.1:0".parse()?, up, args.seed).await?;
    Ok((cluster, Some(Arc::new(proxy))))
}

fn config(
    args: RunArgs,
    workload: Family,
    schema: &Schema,
    level: Isolation,
    built: &Built,
    root: &Path,
) -> RunConfig {
    let drops = args
        .faults
        .nemesis
        .iter()
        .any(|f| matches!(f, Fault::ProxyDrop { .. }));
    let header = Header {
        v: HISTORY_VERSION,
        workload,
        tables: schema.tables().to_vec(),
        indexed: schema
            .tables()
            .iter()
            .filter(|t| schema.is_indexed(t))
            .cloned()
            .collect(),
        target: format!("{}-{}", args.target, level_label(level)),
        seed: args.seed,
    };
    RunConfig {
        header,
        level,
        processes: args.processes,
        duration: args.duration,
        max_txns: args.max_txns,
        txn_timeout: Duration::from_secs(if drops { 1 } else { 10 }),
        faults: args.faults,
        runs_dir: args.runs_dir,
        budget_dir: args.budget_dir,
        repo_root: root.to_path_buf(),
        retention: Retention::default(),
        cost: built.cost.clone(),
        keep_tables: args.keep_tables,
    }
}

fn report(s: &RunSummary, hosted: bool, root: &Path) -> Result<()> {
    println!("run: {}", s.dir.display());
    println!("stopped: {}", s.stop_reason);
    let c = s.counts;
    println!(
        "ops: invoke {}, ok {}, fail {}, info {}",
        c.invoke, c.ok, c.fail, c.info
    );
    if let Some(u) = &s.usage {
        println!(
            "budget charged: {} rows, {} requests, {} milli-CU-h, {} egress bytes",
            u.rows_written, u.requests, u.milli_cu_hours, u.egress_bytes
        );
    }
    let report = check_file(&s.history, &[], None)?;
    let text = serde_json::to_string_pretty(&report)?;
    std::fs::write(s.dir.join("report.json"), &text)?;
    if hosted {
        // Vendor results go only to the git-ignored private findings folder.
        let name = s.dir.file_name().context("run directory name")?;
        let private = root.join("findings/private").join(name);
        std::fs::create_dir_all(&private)?;
        std::fs::write(private.join("report.json"), &text)?;
        std::fs::copy(&s.history, private.join("history.jsonl"))?;
        println!("private copy: {}", private.display());
    }
    println!("{}", summary(&report));
    Ok(())
}

/// `anomaly run`.
pub async fn run(args: RunArgs, root: &Path) -> Result<i32> {
    let workload = family(&args.workload)?;
    let schema = default_schema()?;
    let (cluster, proxy) = infrastructure(&args, root).await?;
    let pg_port = proxy.as_ref().map(|p| p.addr().port());
    let built = targets::build(&args.target, &schema, root, pg_port).await?;
    let level = args
        .level
        .or_else(|| built.target.capabilities().levels.last().copied())
        .context("target has no levels")?;
    let nemesis: Option<Arc<dyn Nemesis>> = (!args.faults.nemesis.is_empty()).then(|| {
        Arc::new(CliNemesis {
            proxy: proxy.clone().map(ProxyNemesis::new),
            pg: built.pg.clone().map(|p| (p, cluster.clone())),
            child: built.child.clone(),
        }) as Arc<dyn Nemesis>
    });
    let source = ListAppendSource::new(args.seed, 2, 8, None);
    let hosted = built.target.capabilities().hosted;
    let cfg = config(args, workload, &schema, level, &built, root);
    let s = anomaly_runner::run(Arc::clone(&built.target), source, cfg, nemesis).await?;
    report(&s, hosted, root)?;
    Ok(0)
}

fn level_label(l: Isolation) -> &'static str {
    match l {
        Isolation::ReadUncommitted => "ru",
        Isolation::ReadCommitted => "rc",
        Isolation::RepeatableRead => "rr",
        Isolation::Snapshot => "si",
        Isolation::Serializable => "ser",
    }
}

/// `anomaly serve-turso`: the child-process engine.
pub async fn serve_turso(path: &Path, mode: &str, tables: &str, indexed: &str) -> Result<()> {
    let mode = match mode {
        "default" => TursoMode::Default,
        "mvcc" => TursoMode::Mvcc,
        other => bail!("unknown mode {other:?}"),
    };
    let split = |s: &str| {
        s.split(',')
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let schema = Schema::new(&split(tables), &split(indexed))?;
    proto::serve_stdio(path, mode, schema).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing() {
        assert_eq!(parse_level("rr").unwrap(), Isolation::RepeatableRead);
        assert!(parse_level("x").is_err());
        assert_eq!(parse_duration("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(parse_duration("5").unwrap(), Duration::from_secs(5));
        assert_eq!(parse_duration("7s").unwrap(), Duration::from_secs(7));
        assert!(parse_duration("x").is_err());
        let p =
            parse_faults("timeout,retry,hop,reset,delay,drop,terminate,restart,kill,none").unwrap();
        assert_eq!(p.nemesis.len(), 6);
        assert!(p.timeout.is_some() && p.retries == 2 && p.hop_every == 5);
        assert!(needs_proxy(&p));
        assert!(!needs_proxy(&parse_faults("terminate").unwrap()));
        assert!(parse_faults("bogus").is_err());
        assert!(family("d").is_ok());
        assert!(family("a").is_err());
        assert_eq!(level_label(Isolation::Snapshot), "si");
        assert_eq!(default_schema().unwrap().tables().len(), 2);
    }
}
