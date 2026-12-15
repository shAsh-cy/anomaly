//! PostgreSQL adapter against a local cluster: every micro-operation at
//! RC, RR and SER on indexed and unindexed tables, serialization failure,
//! deadlock, FOR UPDATE blocking and sentinel handling.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

mod support;

use anomaly_history::Mop;
use anomaly_target::{EndpointKind, Isolation, Target, TxnOutcome};
use std::time::Duration;

#[tokio::test]
async fn conformance_all_levels() {
    let Some(c) = support::main_cluster().await else {
        return;
    };
    for (i, level) in [
        Isolation::ReadCommitted,
        Isolation::RepeatableRead,
        Isolation::Serializable,
    ]
    .into_iter()
    .enumerate()
    {
        let schema = support::schema(&format!("pgconf{i}"));
        let tables = schema.tables().to_vec();
        let t = support::pg_target(&c, c.port(), "anomaly-test-conf", schema);
        support::conformance::run(&t, &tables, level).await;
    }
}

#[tokio::test]
async fn sentinel_and_pooler_endpoint() {
    let Some(c) = support::main_cluster().await else {
        return;
    };
    let schema = support::schema("pgsent");
    let tables = schema.tables().to_vec();
    // A database of its own: other tests create the sentinel concurrently.
    let side = support::raw(&c, "anomaly-test-side").await;
    let exists = side
        .query_opt(
            "SELECT 1 FROM pg_database WHERE datname = 'anomaly_sent'",
            &[],
        )
        .await
        .unwrap();
    if exists.is_none() {
        side.batch_execute("CREATE DATABASE anomaly_sent")
            .await
            .unwrap();
    }
    let url = c
        .url_via(c.port(), "anomaly-test-sent")
        .replace("/anomaly?", "/anomaly_sent?");
    let ep = anomaly_adapters::pg::PgEndpoints {
        primary: url.clone(),
        pooler: Some(url),
        replica: None,
    };
    let t = anomaly_adapters::pg::PgTarget::new("postgres", &ep, schema, None).unwrap();
    t.teardown(&tables).await.unwrap();
    t.teardown(&["anomaly_sentinel".to_string()]).await.unwrap();
    assert!(!t.has_sentinel().await.unwrap());
    t.init(&tables).await.unwrap();
    assert!(t.has_sentinel().await.unwrap());
    let mut s = t.connect(EndpointKind::Pooler).await.unwrap();
    assert_eq!(s.endpoint(), EndpointKind::Pooler);
    let o = s
        .execute(
            &[Mop::R {
                tbl: 0,
                id: 1,
                lock: false,
                out: None,
            }],
            Isolation::RepeatableRead,
        )
        .await;
    assert!(matches!(o, TxnOutcome::Ok(_)));
    assert!(t.connect(EndpointKind::Replica).await.is_err());
    assert!(t.init(&["bad name".to_string()]).await.is_err());
    assert!(t.teardown(&["bad".to_string()]).await.is_err());
    t.teardown(&tables).await.unwrap();
}

async fn setup(
    name: &str,
    app: &str,
) -> Option<(
    anomaly_adapters::pg::PgCluster,
    anomaly_adapters::pg::PgTarget,
    Vec<String>,
)> {
    let c = support::main_cluster().await?;
    let schema = support::schema(name);
    let tables = schema.tables().to_vec();
    let t = support::pg_target(&c, c.port(), app, schema);
    t.teardown(&tables).await.unwrap();
    t.init(&tables).await.unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let ins = |id, tok| Mop::Ins {
        tbl: 0,
        id,
        tok,
        attr: 0,
        wbit: u32::try_from(id).unwrap(),
        grp: 0,
    };
    assert!(matches!(
        s.execute(&[ins(1, 1), ins(2, 2)], Isolation::ReadCommitted)
            .await,
        TxnOutcome::Ok(_)
    ));
    Some((c, t, tables))
}

#[tokio::test]
async fn serialization_failure_under_repeatable_read() {
    let Some((c, t, tables)) = setup("pgser", "anomaly-test-ser").await else {
        return;
    };
    let side = support::raw(&c, "anomaly-test-ser-side").await;
    side.batch_execute(&format!(
        "BEGIN; UPDATE {} SET trace = trace || ',100' WHERE id = 1",
        tables[0]
    ))
    .await
    .unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let txn = [
        Mop::R {
            tbl: 0,
            id: 1,
            lock: false,
            out: None,
        },
        Mop::Ap {
            tbl: 0,
            id: 1,
            tok: 3,
        },
    ];
    let run = tokio::spawn(async move { s.execute(&txn, Isolation::RepeatableRead).await });
    tokio::time::sleep(Duration::from_millis(500)).await;
    side.batch_execute("COMMIT").await.unwrap();
    let o = run.await.unwrap();
    assert!(
        matches!(o, TxnOutcome::Fail { ref error } if error.starts_with("serialization-failure")),
        "{o:?}"
    );
    t.teardown(&tables).await.unwrap();
}

#[tokio::test]
async fn for_update_waits_and_reads_latest_under_read_committed() {
    let Some((c, t, tables)) = setup("pgfu", "anomaly-test-fu").await else {
        return;
    };
    let side = support::raw(&c, "anomaly-test-fu-side").await;
    side.batch_execute(&format!(
        "BEGIN; UPDATE {} SET trace = trace || ',100' WHERE id = 1",
        tables[0]
    ))
    .await
    .unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let txn = [Mop::R {
        tbl: 0,
        id: 1,
        lock: true,
        out: None,
    }];
    let run = tokio::spawn(async move { s.execute(&txn, Isolation::ReadCommitted).await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !run.is_finished(),
        "FOR UPDATE did not wait for the row lock"
    );
    side.batch_execute("COMMIT").await.unwrap();
    match run.await.unwrap() {
        TxnOutcome::Ok(m) => assert_eq!(
            m[0],
            Mop::R {
                tbl: 0,
                id: 1,
                lock: true,
                out: Some(vec![1, 100])
            }
        ),
        other => panic!("{other:?}"),
    }
    t.teardown(&tables).await.unwrap();
}

#[tokio::test]
async fn deadlock_is_a_failure() {
    let Some((c, t, tables)) = setup("pgdl", "anomaly-test-dl").await else {
        return;
    };
    let side = support::raw(&c, "anomaly-test-dl-side").await;
    let tb = tables[0].clone();
    side.batch_execute(&format!(
        "BEGIN; UPDATE {tb} SET trace = trace || ',100' WHERE id = 1"
    ))
    .await
    .unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let txn = [
        Mop::Ap {
            tbl: 0,
            id: 2,
            tok: 3,
        },
        Mop::Ap {
            tbl: 0,
            id: 1,
            tok: 4,
        },
    ];
    let run = tokio::spawn(async move { s.execute(&txn, Isolation::ReadCommitted).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let side_res = side
        .batch_execute(&format!(
            "UPDATE {tb} SET trace = trace || ',101' WHERE id = 2"
        ))
        .await;
    let _ = side
        .batch_execute(if side_res.is_ok() {
            "COMMIT"
        } else {
            "ROLLBACK"
        })
        .await;
    let o = run.await.unwrap();
    let ours = matches!(o, TxnOutcome::Fail { ref error } if error.starts_with("deadlock"));
    let theirs = side_res
        .as_ref()
        .err()
        .and_then(|e| e.code())
        .is_some_and(|c| c.code() == "40P01");
    assert!(ours || theirs, "no deadlock reported: {o:?} {side_res:?}");
    t.teardown(&tables).await.unwrap();
}

async fn connects(url: &str) -> bool {
    tokio_postgres::connect(url, tokio_postgres::NoTls)
        .await
        .is_ok()
}

#[tokio::test]
async fn cluster_requires_its_password() {
    let Some(c) = support::main_cluster().await else {
        return;
    };
    let port = c.port();
    assert!(!connects(&format!("postgres://anomaly@127.0.0.1:{port}/anomaly")).await);
    assert!(
        !connects(&format!(
            "postgres://anomaly:wrong@127.0.0.1:{port}/anomaly"
        ))
        .await
    );
    assert!(connects(&c.url("anomaly-test-auth")).await);
    let pg = support::repo_root().join(".local-data/pg");
    let dir = anomaly_adapters::pg::local::socket_dir(&pg.join("main.s"), &pg.join("main"));
    let sock = dir.join(format!(".s.PGSQL.{port}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&sock).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{}", sock.display());
        let pw = std::fs::metadata(c.password_file())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(pw & 0o777, 0o600);
    }
}

#[tokio::test]
async fn trust_cluster_is_upgraded() {
    let Some(bin) = std::env::var_os("ANOMALY_PG_BIN").map(std::path::PathBuf::from) else {
        return;
    };
    let pg = support::repo_root().join(".local-data/pg");
    let (data, sock) = (pg.join("legacy"), pg.join("ls"));
    let port =
        anomaly_adapters::pg::local::open(&bin, &support::repo_root(), "legacy", &data, &sock)
            .await
            .unwrap()
            .cluster
            .port();
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_file(data.with_extension("password"));
    std::fs::create_dir_all(&data).unwrap();
    // A cluster as created before authentication was required.
    let out = std::process::Command::new(bin.join("initdb"))
        .args(["-D", data.to_str().unwrap(), "-U", "anomaly", "-A", "trust"])
        .arg("--no-instructions")
        .output()
        .unwrap();
    assert!(out.status.success());
    let c = anomaly_adapters::pg::PgCluster::new(&bin, &data, &sock, port);
    c.ensure_running().await.unwrap();
    let hba = std::fs::read_to_string(data.join("pg_hba.conf")).unwrap();
    let ok = !connects(&format!("postgres://anomaly@127.0.0.1:{port}/anomaly")).await
        && connects(&c.url("anomaly-test-legacy")).await
        && !hba.contains("trust");
    c.stop().await.unwrap();
    let _ = std::fs::remove_dir_all(&data);
    assert!(ok, "{hba}");
}
