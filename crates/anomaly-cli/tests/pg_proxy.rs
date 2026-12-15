//! PostgreSQL adapter through the fault proxy: a reset while idle (the
//! session reconnects) and a reset while `COMMIT` is in flight, which must
//! be recorded `info` because the server may still commit.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

use anomaly_adapters::Schema;
use anomaly_adapters::pg::{PgCluster, PgEndpoints, PgTarget};
use anomaly_faultproxy::FaultProxy;
use anomaly_history::Mop;
use anomaly_target::{EndpointKind, Isolation, Session, Target, TxnOutcome};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn repo() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    p.canonicalize().unwrap_or(p)
}

fn psql(bin: &Path, c: &PgCluster, sql: &str) {
    let out = Command::new(bin.join("psql"))
        .env("PGPASSWORD", c.password().unwrap())
        .args([
            "-h",
            "127.0.0.1",
            "-p",
            &c.port().to_string(),
            "-U",
            "anomaly",
            "-d",
            "anomaly",
            "-v",
            "ON_ERROR_STOP=1",
            "-c",
            sql,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

async fn read_eventually(s: &mut Box<dyn Session>, id: u64) -> Vec<u64> {
    for _ in 0..50 {
        if let TxnOutcome::Ok(m) = s
            .execute(
                &[Mop::R {
                    tbl: 0,
                    id,
                    lock: false,
                    out: None,
                }],
                Isolation::ReadCommitted,
            )
            .await
            && let Mop::R { out: Some(t), .. } = &m[0]
        {
            return t.clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("session never recovered");
}

#[tokio::test]
async fn proxy_reset_while_idle_and_during_commit() {
    let Some(bin) = std::env::var_os("ANOMALY_PG_BIN").map(PathBuf::from) else {
        eprintln!("skipping: ANOMALY_PG_BIN is not set");
        return;
    };
    let c = anomaly_adapters::pg::local::open_default(&bin, &repo(), "fault")
        .await
        .unwrap()
        .cluster;
    c.ensure_running().await.unwrap();
    let up = format!("127.0.0.1:{}", c.port()).parse().unwrap();
    let proxy = FaultProxy::start("127.0.0.1:0".parse().unwrap(), up, 7)
        .await
        .unwrap();
    let tables = vec![
        "anomaly_pgproxy".to_string(),
        "anomaly_pgproxy_ix".to_string(),
    ];
    let schema = Schema::new(&tables, &tables[1..]).unwrap();
    let ep = PgEndpoints {
        primary: c.url_via(proxy.addr().port(), "anomaly-test-proxy"),
        ..PgEndpoints::default()
    };
    let t = PgTarget::new("postgres", &ep, schema, None).unwrap();
    t.teardown(&tables).await.unwrap();
    t.init(&tables).await.unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let ins = [Mop::Ins {
        tbl: 0,
        id: 1,
        tok: 1,
        attr: 0,
        wbit: 0,
        grp: 0,
    }];
    assert!(matches!(
        s.execute(&ins, Isolation::ReadCommitted).await,
        TxnOutcome::Ok(_)
    ));
    assert!(proxy.reset_all() >= 1);
    assert_eq!(read_eventually(&mut s, 1).await, vec![1]);
    // A deferred trigger makes COMMIT take a second; the reset lands in it.
    psql(
        &bin,
        &c,
        "CREATE OR REPLACE FUNCTION anomaly_test_slow() RETURNS trigger AS $$ BEGIN PERFORM pg_sleep(1); RETURN NULL; END $$ LANGUAGE plpgsql",
    );
    psql(
        &bin,
        &c,
        "CREATE CONSTRAINT TRIGGER slow_commit AFTER UPDATE ON anomaly_pgproxy DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION anomaly_test_slow()",
    );
    let run = tokio::spawn(async move {
        let o = s
            .execute(
                &[Mop::Ap {
                    tbl: 0,
                    id: 1,
                    tok: 2,
                }],
                Isolation::ReadCommitted,
            )
            .await;
        (o, s)
    });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(proxy.reset_random().is_some());
    let (o, mut s) = run.await.unwrap();
    assert!(
        matches!(o, TxnOutcome::Info { ref error, .. } if error.starts_with("connection")),
        "{o:?}"
    );
    // The server finished the commit after the client lost it.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(read_eventually(&mut s, 1).await, vec![1, 2]);
    t.teardown(&tables).await.unwrap();
}
