//! Shared helpers for adapter integration tests.
#![allow(dead_code, clippy::missing_panics_doc)]

pub mod conformance;
pub mod http;

use anomaly_adapters::Schema;
use anomaly_adapters::pg::{PgCluster, PgEndpoints, PgTarget};
use std::path::PathBuf;

/// Canonical repository root (short paths keep Unix sockets under the
/// 107-byte limit).
pub fn repo_root() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    p.canonicalize().unwrap_or(p)
}

/// A scratch directory under `.local-data/test/<name>`, emptied.
pub fn scratch(name: &str) -> PathBuf {
    let d = repo_root().join(".local-data/test").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Tables `anomaly_<name>` (no index) and `anomaly_<name>_ix` (indexed).
pub fn schema(name: &str) -> Schema {
    let t = vec![format!("anomaly_{name}"), format!("anomaly_{name}_ix")];
    Schema::new(&t, &t[1..]).unwrap()
}

fn pg_bin() -> Option<PathBuf> {
    let bin = std::env::var_os("ANOMALY_PG_BIN").map(PathBuf::from);
    if bin.is_none() {
        eprintln!("skipping: ANOMALY_PG_BIN is not set (source tools/oracles/env.sh)");
    }
    bin
}

fn port(var: &str, default: u16) -> u16 {
    std::env::var(var)
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(default)
}

/// The shared local cluster (`.local-data/pg/main`, port 54329 or
/// `ANOMALY_PG_PORT`), started if needed. `None` skips the test.
pub async fn main_cluster() -> Option<PgCluster> {
    let bin = pg_bin()?;
    let pg = repo_root().join(".local-data/pg");
    let c = PgCluster::new(
        &bin,
        &pg.join("main"),
        &pg.join("sock"),
        port("ANOMALY_PG_PORT", 54329),
    );
    c.ensure_running().await.unwrap();
    Some(c)
}

/// A second cluster for tests that restart the server
/// (`.local-data/pg/fault`, port 54330 or `ANOMALY_PG_FAULT_PORT`).
pub async fn fault_cluster() -> Option<PgCluster> {
    let bin = pg_bin()?;
    let pg = repo_root().join(".local-data/pg");
    let c = PgCluster::new(
        &bin,
        &pg.join("fault"),
        &pg.join("fs"),
        port("ANOMALY_PG_FAULT_PORT", 54330),
    );
    c.ensure_running().await.unwrap();
    Some(c)
}

/// A local PostgreSQL target through `port` with `application_name` `app`.
pub fn pg_target(c: &PgCluster, port: u16, app: &str, schema: Schema) -> PgTarget {
    let ep = PgEndpoints {
        primary: c.url_via(port, app),
        pooler: Some(c.url_via(port, app)),
        replica: None,
    };
    PgTarget::new("postgres", &ep, schema, None).unwrap()
}

/// A raw client for side effects (locks, triggers).
pub async fn raw(c: &PgCluster, app: &str) -> tokio_postgres::Client {
    let (client, conn) = tokio_postgres::connect(&c.url(app), tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(async move { drop(conn.await) });
    client
}
