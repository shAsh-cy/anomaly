//! Building targets from `--target` and the environment (`.env`).
//! Connection strings and tokens are read here and never printed.

use crate::dotenv::var;
use anomaly_adapters::Schema;
use anomaly_adapters::budgets;
use anomaly_adapters::libsql::LibsqlTarget;
use anomaly_adapters::pg::{PgCluster, PgEndpoints, PgTarget};
use anomaly_adapters::sqlite::SqliteTarget;
use anomaly_adapters::turso::child::TursoChildTarget;
use anomaly_adapters::turso::{TursoMode, TursoTarget};
use anomaly_adapters::worker::{Backend, WorkerTarget};
use anomaly_runner::CostModel;
use anomaly_target::Target;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Target names accepted by `--target`.
pub const TARGETS: &[&str] = &[
    "postgres",
    "neon",
    "sqlite",
    "turso",
    "turso-mvcc",
    "turso-child",
    "turso-mvcc-child",
    "turso-cloud",
    "d1",
    "do",
];

/// Default port of the local PostgreSQL cluster.
pub const LOCAL_PG_PORT: u16 = 54329;

/// A built target and the concrete handles fault injection needs.
pub struct Built {
    /// The target.
    pub target: Arc<dyn Target>,
    /// Set for local PostgreSQL.
    pub pg: Option<Arc<PgTarget>>,
    /// Set for child-process Turso.
    pub child: Option<Arc<TursoChildTarget>>,
    /// Usage estimates.
    pub cost: CostModel,
}

fn need(key: &str) -> Result<String> {
    var(key).with_context(|| format!("{key} is not set (see .env.example)"))
}

/// Local PostgreSQL port: `ANOMALY_PG_PORT` or 54329.
pub fn local_pg_port() -> Result<u16> {
    var("ANOMALY_PG_PORT").map_or(Ok(LOCAL_PG_PORT), |p| p.parse().context("ANOMALY_PG_PORT"))
}

/// The local cluster: data in `ANOMALY_PG_DATA` (default
/// `<repo>/.local-data/pg/main`), socket in `ANOMALY_PG_SOCK` (default
/// `<repo>/.local-data/pg/sock`).
pub fn local_cluster(root: &Path) -> Result<PgCluster> {
    let bin = need("ANOMALY_PG_BIN")?;
    let pg = root.join(".local-data/pg");
    let data = var("ANOMALY_PG_DATA").map_or_else(|| pg.join("main"), PathBuf::from);
    let sock = var("ANOMALY_PG_SOCK").map_or_else(|| pg.join("sock"), PathBuf::from);
    Ok(PgCluster::new(
        Path::new(&bin),
        &data,
        &sock,
        local_pg_port()?,
    ))
}

/// `ANOMALY_PG_URL`, or the local cluster's URL with its generated
/// password.
fn local_pg_url(root: &Path, port: u16) -> Result<String> {
    match var("ANOMALY_PG_URL") {
        Some(u) => Ok(u),
        None => Ok(local_cluster(root)?.url_via(port, "anomaly-run")),
    }
}

fn hosted_cost(neon: bool) -> CostModel {
    CostModel {
        rows_per_write: budgets::ROWS_PER_WRITE,
        requests_per_txn: 1,
        milli_cu: if neon { budgets::NEON_MILLI_CU } else { 0 },
        idle_tail: if neon {
            Duration::from_secs(budgets::NEON_IDLE_TAIL_SECS)
        } else {
            Duration::ZERO
        },
        egress_overhead: 512,
    }
}

fn data_path(root: &Path, key: &str, default: &str) -> Result<PathBuf> {
    let p = var(key).map_or_else(|| root.join(default), PathBuf::from);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    Ok(p)
}

fn turso_path(root: &Path, file: &str) -> Result<PathBuf> {
    let dir =
        var("ANOMALY_TURSO_DIR").map_or_else(|| root.join(".local-data/turso"), PathBuf::from);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir.join(file))
}

fn plain(target: Arc<dyn Target>) -> Built {
    Built {
        target,
        pg: None,
        child: None,
        cost: CostModel::default(),
    }
}

/// Build `name`. `pg_port` overrides the local PostgreSQL port (a fault
/// proxy in front of it).
pub async fn build(
    name: &str,
    schema: &Schema,
    root: &Path,
    pg_port: Option<u16>,
) -> Result<Built> {
    let s = || schema.clone();
    Ok(match name {
        "postgres" => {
            let port = pg_port.map_or_else(local_pg_port, Ok)?;
            let ep = PgEndpoints {
                primary: local_pg_url(root, port)?,
                pooler: var("ANOMALY_PG_POOLER_URL"),
                replica: var("ANOMALY_PG_REPLICA_URL"),
            };
            let pg = Arc::new(PgTarget::new("postgres", &ep, s(), None)?);
            Built {
                target: pg.clone(),
                pg: Some(pg),
                child: None,
                cost: CostModel::default(),
            }
        }
        "neon" => {
            let ep = PgEndpoints {
                primary: need("NEON_DIRECT_URL")?,
                pooler: var("NEON_POOLED_URL"),
                replica: var("NEON_REPLICA_URL"),
            };
            let t = PgTarget::new("neon", &ep, s(), Some(budgets::neon()))?;
            if !t.capabilities().hosted {
                bail!("NEON_DIRECT_URL points at this machine; use --target postgres");
            }
            Built {
                cost: hosted_cost(true),
                ..plain(Arc::new(t))
            }
        }
        "sqlite" => plain(Arc::new(SqliteTarget::new(
            &data_path(root, "ANOMALY_SQLITE_PATH", ".local-data/sqlite/anomaly.db")?,
            s(),
        ))),
        "turso" | "turso-mvcc" => {
            let (mode, file) = turso_mode(name);
            let p = turso_path(root, file)?;
            plain(Arc::new(TursoTarget::open(&p, mode, s()).await?))
        }
        "turso-child" | "turso-mvcc-child" => {
            let (mode, file) = turso_mode(name);
            let p = turso_path(root, &format!("child-{file}"))?;
            let child = Arc::new(TursoChildTarget::new(
                std::env::current_exe()?,
                serve_args(&p, mode, schema),
                mode,
            ));
            Built {
                target: child.clone(),
                pg: None,
                child: Some(child),
                cost: CostModel::default(),
            }
        }
        "turso-cloud" => {
            let t = LibsqlTarget::new(
                &need("TURSO_URL")?,
                &need("TURSO_TOKEN")?,
                s(),
                Some(budgets::turso_cloud()),
            )?;
            Built {
                cost: hosted_cost(false),
                ..plain(Arc::new(t))
            }
        }
        "d1" | "do" => {
            let (backend, budget) = if name == "d1" {
                (Backend::D1, budgets::d1())
            } else {
                (Backend::Do, budgets::durable_objects())
            };
            let t = WorkerTarget::new(
                &need("WORKER_URL")?,
                &need("WORKER_SECRET")?,
                backend,
                schema,
                Some(budget),
            )?;
            Built {
                cost: hosted_cost(false),
                ..plain(Arc::new(t))
            }
        }
        other => bail!(
            "unknown target {other:?}; expected one of {}",
            TARGETS.join(", ")
        ),
    })
}

fn turso_mode(name: &str) -> (TursoMode, &'static str) {
    if name.contains("mvcc") {
        (TursoMode::Mvcc, "mvcc.db")
    } else {
        (TursoMode::Default, "default.db")
    }
}

/// Arguments for `anomaly serve-turso`.
pub fn serve_args(path: &Path, mode: TursoMode, schema: &Schema) -> Vec<String> {
    let indexed: Vec<&str> = schema
        .tables()
        .iter()
        .filter(|t| schema.is_indexed(t))
        .map(String::as_str)
        .collect();
    vec![
        "serve-turso".into(),
        "--path".into(),
        path.display().to_string(),
        "--mode".into(),
        if mode == TursoMode::Mvcc {
            "mvcc".into()
        } else {
            "default".into()
        },
        "--tables".into(),
        schema.tables().join(","),
        "--indexed".into(),
        indexed.join(","),
    ]
}
