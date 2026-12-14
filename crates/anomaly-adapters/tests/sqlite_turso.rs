//! SQLite (rusqlite, WAL) and Turso (default and MVCC modes) against
//! local files: the conformance suite, several connections to one file,
//! write-lock contention and the in-process child protocol.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

mod support;

use anomaly_adapters::sqlite::SqliteTarget;
use anomaly_adapters::turso::proto::{Cmd, Reply, Request, Response, serve};
use anomaly_adapters::turso::{TursoMode, TursoTarget};
use anomaly_history::Mop;
use anomaly_target::{EndpointKind, Isolation, Target, TxnOutcome};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::test]
async fn sqlite_conformance() {
    let dir = support::scratch("sqlite-conf");
    let schema = support::schema("sq");
    let tables = schema.tables().to_vec();
    let t = SqliteTarget::new(&dir.join("db.sqlite"), schema);
    assert!(!t.has_sentinel().await.unwrap());
    support::conformance::run(&t, &tables, Isolation::Serializable).await;
    assert_eq!(t.name(), "sqlite");
    assert!(t.budget().is_none());
}

#[tokio::test]
async fn sqlite_two_connections_see_each_other() {
    let dir = support::scratch("sqlite-two");
    let schema = support::schema("sq2");
    let tables = schema.tables().to_vec();
    let t = SqliteTarget::new(&dir.join("db.sqlite"), schema);
    t.init(&tables).await.unwrap();
    let mut a = t.connect(EndpointKind::Primary).await.unwrap();
    let mut b = t.connect(EndpointKind::Primary).await.unwrap();
    let ins = [Mop::Ins {
        tbl: 0,
        id: 1,
        tok: 1,
        attr: 0,
        wbit: 0,
        grp: 0,
    }];
    assert!(matches!(
        a.execute(&ins, Isolation::Serializable).await,
        TxnOutcome::Ok(_)
    ));
    let o = b
        .execute(
            &[Mop::R {
                tbl: 0,
                id: 1,
                lock: false,
                out: None,
            }],
            Isolation::Serializable,
        )
        .await;
    assert_eq!(
        o,
        TxnOutcome::Ok(vec![Mop::R {
            tbl: 0,
            id: 1,
            lock: false,
            out: Some(vec![1])
        }])
    );
    // Concurrent writers serialise on the write lock; all commit.
    let mut handles = Vec::new();
    for (i, mut s) in [a, b].into_iter().enumerate() {
        handles.push(tokio::spawn(async move {
            let mut oks = 0;
            for k in 0..20u64 {
                let tok = 100 + k * 2 + i as u64;
                if let TxnOutcome::Ok(_) = s
                    .execute(&[Mop::Ap { tbl: 0, id: 1, tok }], Isolation::Serializable)
                    .await
                {
                    oks += 1;
                }
            }
            oks
        }));
    }
    let mut total = 0;
    for h in handles {
        total += h.await.unwrap();
    }
    assert_eq!(total, 40);
    assert!(t.connect(EndpointKind::Pooler).await.is_err());
}

#[tokio::test]
async fn turso_default_conformance() {
    let dir = support::scratch("turso-default");
    let schema = support::schema("tu");
    let tables = schema.tables().to_vec();
    let t = TursoTarget::open(&dir.join("db"), TursoMode::Default, schema)
        .await
        .unwrap();
    assert_eq!(t.name(), "turso");
    support::conformance::run(&t, &tables, Isolation::Serializable).await;
}

#[tokio::test]
async fn turso_mvcc_conformance_and_conflict() {
    let dir = support::scratch("turso-mvcc");
    let schema = support::schema("tm");
    let tables = schema.tables().to_vec();
    let t = TursoTarget::open(&dir.join("db"), TursoMode::Mvcc, schema)
        .await
        .unwrap();
    assert_eq!(t.name(), "turso-mvcc");
    support::conformance::run(&t, &tables, Isolation::Snapshot).await;
}

/// What turso 0.8.4 does with two `BEGIN CONCURRENT` writers of one row:
/// the second COMMIT fails, and the adapter must map that to `fail`.
#[tokio::test]
async fn turso_mvcc_write_conflict_is_detected() {
    let dir = support::scratch("turso-conflict");
    let db = turso::Builder::new_local(dir.join("db").to_str().unwrap())
        .build()
        .await
        .unwrap();
    let a = db.connect().unwrap();
    a.pragma_update("journal_mode", "'mvcc'").await.unwrap();
    a.execute("CREATE TABLE k (id INTEGER PRIMARY KEY, v TEXT)", ())
        .await
        .unwrap();
    a.execute("INSERT INTO k VALUES (1, 'x')", ())
        .await
        .unwrap();
    let b = db.connect().unwrap();
    a.execute("BEGIN CONCURRENT", ()).await.unwrap();
    b.execute("BEGIN CONCURRENT", ()).await.unwrap();
    a.execute("UPDATE k SET v = 'a' WHERE id = 1", ())
        .await
        .unwrap();
    let second = match b.execute("UPDATE k SET v = 'b' WHERE id = 1", ()).await {
        Ok(_) => b.execute("COMMIT", ()).await.err(),
        Err(e) => Some(e),
    };
    a.execute("COMMIT", ()).await.unwrap();
    let e = second.expect("second writer must not commit");
    eprintln!("turso conflict error: {e:?}");
    let class = format!("{e:?}");
    assert!(
        class.contains("Busy") || class.to_ascii_lowercase().contains("conflict"),
        "{class}"
    );
}

async fn call(
    w: &mut (impl AsyncWriteExt + Unpin),
    r: &mut (impl AsyncBufReadExt + Unpin),
    id: u64,
    cmd: Cmd,
) -> Reply {
    let mut line = serde_json::to_string(&Request { id, cmd }).unwrap();
    line.push('\n');
    w.write_all(line.as_bytes()).await.unwrap();
    let mut resp = String::new();
    r.read_line(&mut resp).await.unwrap();
    let resp: Response = serde_json::from_str(&resp).unwrap();
    assert_eq!(resp.id, id);
    resp.reply
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one protocol conversation
async fn child_protocol_in_process() {
    let dir = support::scratch("turso-proto");
    let schema = support::schema("tp");
    let tables = schema.tables().to_vec();
    let t = TursoTarget::open(&dir.join("db"), TursoMode::Default, schema)
        .await
        .unwrap();
    let (client, server) = tokio::io::duplex(1 << 16);
    let (sr, sw) = tokio::io::split(server);
    let srv = tokio::spawn(serve(t, BufReader::new(sr), sw));
    let (cr, mut cw) = tokio::io::split(client);
    let mut cr = BufReader::new(cr);
    assert_eq!(
        call(&mut cw, &mut cr, 1, Cmd::HasSentinel).await,
        Reply::Bool { value: false }
    );
    assert_eq!(
        call(
            &mut cw,
            &mut cr,
            2,
            Cmd::Init {
                tables: tables.clone()
            }
        )
        .await,
        Reply::Done
    );
    assert_eq!(
        call(&mut cw, &mut cr, 3, Cmd::Open { session: 7 }).await,
        Reply::Done
    );
    let txn = vec![Mop::Ins {
        tbl: 0,
        id: 1,
        tok: 1,
        attr: 0,
        wbit: 0,
        grp: 0,
    }];
    let r = call(
        &mut cw,
        &mut cr,
        4,
        Cmd::Txn {
            session: 7,
            level: Isolation::Serializable,
            txn: txn.clone(),
        },
    )
    .await;
    assert_eq!(r.into_outcome(), TxnOutcome::Ok(txn.clone()));
    let r = call(
        &mut cw,
        &mut cr,
        5,
        Cmd::Txn {
            session: 7,
            level: Isolation::Serializable,
            txn,
        },
    )
    .await;
    assert_eq!(
        r.into_outcome(),
        TxnOutcome::Fail {
            error: "unique-violation".into()
        }
    );
    let r = call(
        &mut cw,
        &mut cr,
        6,
        Cmd::Txn {
            session: 9,
            level: Isolation::Serializable,
            txn: vec![],
        },
    )
    .await;
    assert!(matches!(r, Reply::Error { .. }));
    assert_eq!(
        call(&mut cw, &mut cr, 7, Cmd::Close { session: 7 }).await,
        Reply::Done
    );
    assert_eq!(
        call(&mut cw, &mut cr, 8, Cmd::Teardown { tables }).await,
        Reply::Done
    );
    assert!(matches!(
        call(
            &mut cw,
            &mut cr,
            9,
            Cmd::Init {
                tables: vec!["x".into()]
            }
        )
        .await,
        Reply::Error { .. }
    ));
    cw.write_all(b"not json\n").await.unwrap();
    drop(cw);
    drop(cr);
    srv.await.unwrap().unwrap();
    assert!(matches!(
        Reply::Done.into_outcome(),
        TxnOutcome::Info { .. }
    ));
}
