//! Two checkouts run their PostgreSQL tests at the same time (ADR 0014):
//! each gets its own cluster on its own port, connects only to it, and a
//! forged lock file cannot point one checkout at the other's server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

mod support;

use anomaly_adapters::pg::local;
use std::path::{Path, PathBuf};

/// Two directories that stand in for separate checkouts.
fn checkouts() -> (PathBuf, PathBuf) {
    let base = support::scratch("checkouts");
    let (a, b) = (base.join("a"), base.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    (a, b)
}

async fn data_directory(c: &anomaly_adapters::pg::PgCluster) -> String {
    let client = support::raw(c, "anomaly-test-checkouts").await;
    client
        .query_one("SHOW data_directory", &[])
        .await
        .unwrap()
        .get(0)
}

/// Start a checkout's cluster and run a small write and read through it.
async fn run_in(bin: &Path, root: &Path) -> (u16, String) {
    let c = local::open_default(bin, root, "main")
        .await
        .unwrap()
        .cluster;
    c.ensure_running().await.unwrap();
    let client = support::raw(&c, "anomaly-test-checkouts").await;
    client
        .batch_execute("CREATE TABLE IF NOT EXISTS t (id int); INSERT INTO t VALUES (1)")
        .await
        .unwrap();
    let n: i64 = client
        .query_one("SELECT count(*) FROM t", &[])
        .await
        .unwrap()
        .get(0);
    assert!(n >= 1);
    (c.port(), data_directory(&c).await)
}

#[tokio::test]
async fn two_checkouts_run_side_by_side() {
    let Some(bin) = std::env::var_os("ANOMALY_PG_BIN").map(PathBuf::from) else {
        eprintln!("skipping: ANOMALY_PG_BIN is not set");
        return;
    };
    let (a, b) = checkouts();
    let ((pa, da), (pb, db)) = tokio::join!(run_in(&bin, &a), run_in(&bin, &b));
    assert_ne!(pa, pb, "both checkouts got port {pa}");
    let canon = |p: &Path| p.canonicalize().unwrap();
    assert_eq!(Path::new(&da), canon(&a.join(".local-data/pg/main")));
    assert_eq!(Path::new(&db), canon(&b.join(".local-data/pg/main")));
    for root in [&a, &b] {
        let lf = std::fs::read_to_string(root.join(".local-data/pg/main.port")).unwrap();
        assert!(
            lf.contains(
                &canon(&root.join(".local-data/pg/main"))
                    .display()
                    .to_string()
            )
        );
    }

    // Reopening a running cluster finds its own port again.
    let again = local::open_default(&bin, &a, "main").await.unwrap().cluster;
    assert_eq!(again.port(), pa);

    // A lock file in b that names a's port (as a copied checkout would)
    // is not trusted once b's cluster is stopped: the port is busy, so b
    // allocates another one and never connects to a's server.
    let cb = local::open_default(&bin, &b, "main").await.unwrap().cluster;
    cb.stop().await.unwrap();
    let data_b = canon(&b.join(".local-data/pg/main"));
    std::fs::write(
        b.join(".local-data/pg/main.port"),
        format!("port {pa}\ndata {}\n", data_b.display()),
    )
    .unwrap();
    let cb = local::open_default(&bin, &b, "main").await.unwrap().cluster;
    assert_ne!(cb.port(), pa);
    cb.ensure_running().await.unwrap();
    assert_eq!(Path::new(&data_directory(&cb).await), data_b);

    // A data directory outside the checkout is refused.
    let e = local::open(
        &bin,
        &b,
        "main",
        &a.join(".local-data/pg/main"),
        &b.join("s"),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("outside this checkout"), "{e}");

    let ca = local::open_default(&bin, &a, "main").await.unwrap().cluster;
    ca.stop().await.unwrap();
    cb.stop().await.unwrap();
}
