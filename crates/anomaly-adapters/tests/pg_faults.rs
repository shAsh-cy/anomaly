//! Faults against local PostgreSQL: backend termination and immediate
//! shutdown and restart. Proxy resets are tested in
//! `crates/anomaly-cli/tests/pg_proxy.rs`, which can use the fault proxy.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

mod support;

use anomaly_adapters::pg::terminate_backends;
use anomaly_history::Mop;
use anomaly_target::{EndpointKind, Isolation, Session, Target, TxnOutcome};
use std::time::Duration;

fn ins(id: u64, tok: u64) -> Mop {
    Mop::Ins {
        tbl: 0,
        id,
        tok,
        attr: 0,
        wbit: u32::try_from(id).unwrap(),
        grp: 0,
    }
}

fn read(id: u64) -> Mop {
    Mop::R {
        tbl: 0,
        id,
        lock: false,
        out: None,
    }
}

/// Retry a read until the session has reconnected; returns the trace.
async fn read_eventually(s: &mut Box<dyn Session>, id: u64) -> Vec<u64> {
    for _ in 0..50 {
        if let TxnOutcome::Ok(m) = s.execute(&[read(id)], Isolation::ReadCommitted).await
            && let Mop::R { out: Some(t), .. } = &m[0]
        {
            return t.clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("session never recovered");
}

#[tokio::test]
async fn terminate_backend_fails_open_transaction_then_reconnects() {
    let Some(c) = support::main_cluster().await else {
        return;
    };
    let schema = support::schema("pgterm");
    let tables = schema.tables().to_vec();
    let t = support::pg_target(&c, c.port(), "anomaly-test-term", schema);
    t.teardown(&tables).await.unwrap();
    t.init(&tables).await.unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    assert!(matches!(
        s.execute(&[ins(1, 1)], Isolation::ReadCommitted).await,
        TxnOutcome::Ok(_)
    ));
    let side = support::raw(&c, "anomaly-test-term-side").await;
    side.batch_execute(&format!(
        "BEGIN; UPDATE {} SET trace = trace || ',100' WHERE id = 1",
        tables[0]
    ))
    .await
    .unwrap();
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
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(terminate_backends(&t, "anomaly-test-term").await.unwrap() >= 1);
    let (o, mut s) = run.await.unwrap();
    assert!(matches!(o, TxnOutcome::Fail { .. }), "{o:?}");
    side.batch_execute("ROLLBACK").await.unwrap();
    assert_eq!(read_eventually(&mut s, 1).await, vec![1]);
    t.teardown(&tables).await.unwrap();
}

#[tokio::test]
async fn immediate_restart_keeps_committed_data() {
    let Some(c) = support::fault_cluster().await else {
        return;
    };
    let schema = support::schema("pgrestart");
    let tables = schema.tables().to_vec();
    let t = support::pg_target(&c, c.port(), "anomaly-test-restart", schema);
    t.teardown(&tables).await.unwrap();
    t.init(&tables).await.unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    assert!(matches!(
        s.execute(&[ins(1, 1)], Isolation::Serializable).await,
        TxnOutcome::Ok(_)
    ));
    c.restart_immediate().await.unwrap();
    assert!(c.is_running().await);
    assert_eq!(read_eventually(&mut s, 1).await, vec![1]);
    t.teardown(&tables).await.unwrap();
}
