//! libSQL Hrana-over-HTTP client against an in-test Hrana server that
//! runs statements on a local SQLite file (rusqlite), one connection per
//! stream, keyed by baton.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

mod support;

use anomaly_adapters::libsql::LibsqlTarget;
use anomaly_history::Mop;
use anomaly_target::{EndpointKind, Isolation, Target, TargetError, TxnOutcome};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use support::http::{Req, serve};

struct Hrana {
    path: PathBuf,
    streams: Mutex<HashMap<String, Connection>>,
    next: AtomicU64,
    requests: AtomicU64,
}

fn value(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Integer(i) => json!({"type": "integer", "value": i.to_string()}),
        ValueRef::Text(t) => json!({"type": "text", "value": String::from_utf8_lossy(t)}),
        _ => json!({"type": "null"}),
    }
}

fn code(e: &rusqlite::Error) -> &'static str {
    match e {
        rusqlite::Error::SqliteFailure(f, _)
            if f.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY =>
        {
            "SQLITE_CONSTRAINT_PRIMARYKEY"
        }
        rusqlite::Error::SqliteFailure(f, _) if f.code == ErrorCode::DatabaseBusy => "SQLITE_BUSY",
        _ => "SQLITE_ERROR",
    }
}

fn execute(c: &Connection, stmt: &Value) -> Result<Value, rusqlite::Error> {
    let mut st = c.prepare(stmt["sql"].as_str().unwrap_or_default())?;
    for (i, a) in stmt["args"].as_array().into_iter().flatten().enumerate() {
        match a["type"].as_str() {
            Some("integer") => {
                st.raw_bind_parameter(i + 1, a["value"].as_str().unwrap().parse::<i64>().unwrap())?;
            }
            Some("text") => st.raw_bind_parameter(i + 1, a["value"].as_str().unwrap())?,
            _ => st.raw_bind_parameter(i + 1, rusqlite::types::Null)?,
        }
    }
    let cols = st.column_count();
    if cols == 0 {
        let n = st.raw_execute()?;
        return Ok(
            json!({"cols": [], "rows": [], "affected_row_count": n, "last_insert_rowid": null}),
        );
    }
    let mut rows = st.raw_query();
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        out.push(
            (0..cols)
                .map(|i| value(r.get_ref(i).unwrap()))
                .collect::<Vec<_>>(),
        );
    }
    Ok(json!({"cols": [], "rows": out, "affected_row_count": 0, "last_insert_rowid": null}))
}

impl Hrana {
    fn handle(&self, body: &Value) -> Value {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let mut streams = self.streams.lock().unwrap();
        let conn = if let Some(b) = body["baton"].as_str() {
            streams.remove(b).expect("unknown baton")
        } else {
            let c = Connection::open(&self.path).unwrap();
            c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
            c
        };
        let mut results = Vec::new();
        let mut open = true;
        for r in body["requests"].as_array().unwrap() {
            match r["type"].as_str() {
                Some("execute") => results.push(match execute(&conn, &r["stmt"]) {
                    Ok(res) => json!({"type": "ok", "response": {"type": "execute", "result": res}}),
                    Err(e) => json!({"type": "error", "error": {"message": e.to_string(), "code": code(&e)}}),
                }),
                Some("close") => {
                    open = false;
                    results.push(json!({"type": "ok", "response": {"type": "close"}}));
                }
                _ => results.push(json!({"type": "error", "error": {"message": "unsupported"}})),
            }
        }
        let baton = open.then(|| {
            let b = format!("b{}", self.next.fetch_add(1, Ordering::SeqCst));
            streams.insert(b.clone(), conn);
            b
        });
        json!({"baton": baton, "base_url": null, "results": results})
    }
}

async fn hrana_server(path: PathBuf) -> (String, Arc<Hrana>) {
    let h = Arc::new(Hrana {
        path,
        streams: Mutex::default(),
        next: AtomicU64::new(1),
        requests: AtomicU64::new(0),
    });
    let hh = Arc::clone(&h);
    let addr = serve(move |r: Req| {
        let h = Arc::clone(&hh);
        async move {
            if r.path != "/v2/pipeline" || r.header("authorization") != Some("Bearer tok") {
                return (401, String::new());
            }
            let body: Value = serde_json::from_slice(&r.body).unwrap();
            (200, h.handle(&body).to_string())
        }
    })
    .await;
    (format!("http://{addr}"), h)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conformance_over_hrana() {
    let dir = support::scratch("libsql-conf");
    let (url, h) = hrana_server(dir.join("db.sqlite")).await;
    let schema = support::schema("ls");
    let tables = schema.tables().to_vec();
    let t = LibsqlTarget::new(&url, "tok", schema, None).unwrap();
    assert!(!t.capabilities().hosted && t.budget().is_none());
    assert_eq!(t.name(), "libsql");
    assert!(!t.has_sentinel().await.unwrap());
    support::conformance::run(&t, &tables, Isolation::Serializable).await;
    assert!(h.requests.load(Ordering::SeqCst) > 20);
    // Every stream was closed, including after failures.
    assert!(h.streams.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transport_errors() {
    let dir = support::scratch("libsql-err");
    let (url, _h) = hrana_server(dir.join("db.sqlite")).await;
    let t = LibsqlTarget::new(&url, "wrong", support::schema("le"), None).unwrap();
    assert!(t.has_sentinel().await.is_err());
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let o = s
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
    assert!(
        matches!(o, TxnOutcome::Fail { ref error } if error.starts_with("connection")),
        "{o:?}"
    );
    assert!(matches!(
        s.execute(&[], Isolation::Snapshot).await,
        TxnOutcome::Fail { .. }
    ));
    assert!(t.connect(EndpointKind::Replica).await.is_err());
    assert!(t.init(&["x".into()]).await.is_err());
    assert!(t.teardown(&["x".into()]).await.is_err());
}

#[tokio::test]
async fn response_bodies_are_capped() {
    let cap = anomaly_adapters::http::MAX_RESPONSE_BYTES;
    for with_length in [true, false] {
        let addr =
            support::http::serve_raw(support::http::big_response(cap + 1, with_length)).await;
        let t = LibsqlTarget::new(
            &format!("http://{addr}"),
            "tok",
            support::schema("lb"),
            None,
        )
        .unwrap();
        match t.has_sentinel().await {
            Err(TargetError::Connection(m)) => assert!(m.contains("response above"), "{m}"),
            other => panic!("{other:?}"),
        }
    }
}
