//! Worker HTTP client against an in-test server that answers from the
//! contract fixture (`docs/schema/worker-contract.fixture.json`) and
//! checks every request byte for byte as JSON.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

mod support;

use anomaly_adapters::Schema;
use anomaly_adapters::worker::{Backend, WorkerTarget};
use anomaly_history::Mop;
use anomaly_target::{EndpointKind, Isolation, Target, TargetError, TxnOutcome};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use support::http::{Req, serve};

const SECRET: &str = "test-secret-not-real";

fn fixture() -> Vec<Value> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/schema/worker-contract.fixture.json");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn schema() -> Schema {
    Schema::new(&["anomaly_t0".into()], &[]).unwrap()
}

fn authorised(r: &Req) -> bool {
    r.header("authorization") == Some(&format!("Bearer {SECRET}"))
}

async fn fixture_server() -> String {
    let cases = Arc::new(fixture());
    let addr = serve(move |r: Req| {
        let cases = Arc::clone(&cases);
        async move {
            if r.method != "POST" || r.path != "/v1/txn" {
                return (404, String::new());
            }
            if !authorised(&r) {
                return (
                    401,
                    json!({"status": "fail", "error": "unauthorized", "txn": [], "bookmark": null})
                        .to_string(),
                );
            }
            let body: Value = serde_json::from_slice(&r.body).unwrap();
            if body["tables"][0] == json!("anomaly_sentinel") {
                // Init request: echo the insert. Probe: row 0 exists.
                let txn = if body["txn"][0]["f"] == "ins" {
                    body["txn"].clone()
                } else {
                    json!([{"f": "r", "tbl": 0, "id": 0, "out": [0]}])
                };
                return (
                    200,
                    json!({"status": "ok", "error": null, "bookmark": null, "txn": txn})
                        .to_string(),
                );
            }
            match cases.iter().find(|c| c["request"] == body) {
                Some(c) => (200, c["response"].to_string()),
                None => (
                    400,
                    json!({"status": "fail", "error": "bad-request", "txn": [], "bookmark": null})
                        .to_string(),
                ),
            }
        }
    })
    .await;
    format!("http://{addr}")
}

fn expected(resp: &Value) -> TxnOutcome {
    let txn: Vec<Mop> = serde_json::from_value(resp["txn"].clone()).unwrap();
    match resp["status"].as_str().unwrap() {
        "ok" => TxnOutcome::Ok(txn),
        "fail" => TxnOutcome::Fail {
            error: resp["error"].as_str().unwrap().into(),
        },
        _ => TxnOutcome::Info {
            error: resp["error"].as_str().unwrap_or("").into(),
            partial: txn,
        },
    }
}

#[tokio::test]
async fn fixture_cases_round_trip() {
    let url = fixture_server().await;
    for case in fixture() {
        let backend = if case["request"]["backend"] == "d1" {
            Backend::D1
        } else {
            Backend::Do
        };
        let t = WorkerTarget::new(&url, SECRET, backend, &schema(), None).unwrap();
        assert!(!t.capabilities().hosted && !t.capabilities().interactive);
        assert!(t.has_sentinel().await.unwrap());
        let txn: Vec<Mop> = serde_json::from_value(case["request"]["txn"].clone()).unwrap();
        let mut s = t.connect(EndpointKind::Primary).await.unwrap();
        let o = s.execute(&txn, Isolation::Serializable).await;
        assert_eq!(o, expected(&case["response"]), "case {}", case["name"]);
    }
}

#[tokio::test]
async fn errors_and_refusals() {
    let url = fixture_server().await;
    let t = WorkerTarget::new(&url, "wrong", Backend::Do, &schema(), None).unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let r = [Mop::R {
        tbl: 0,
        id: 1,
        lock: false,
        out: None,
    }];
    assert_eq!(
        s.execute(&r, Isolation::Serializable).await,
        TxnOutcome::Fail {
            error: "unauthorized".into()
        }
    );
    assert!(!t.has_sentinel().await.unwrap());
    assert!(matches!(
        s.execute(&r, Isolation::ReadCommitted).await,
        TxnOutcome::Fail { .. }
    ));
    assert!(t.connect(EndpointKind::Replica).await.is_err());
    assert!(t.init(&[]).await.is_err());
    let good = WorkerTarget::new(&url, SECRET, Backend::Do, &schema(), None).unwrap();
    good.init(&["anomaly_t0".to_string()]).await.unwrap();
    assert!(matches!(
        t.teardown(&[]).await,
        Err(TargetError::Unsupported(_))
    ));
    let big = [Mop::Ins {
        tbl: 0,
        id: 1,
        tok: 1,
        attr: 0,
        wbit: 4097,
        grp: 0,
    }];
    assert!(
        matches!(s.execute(&big, Isolation::Serializable).await, TxnOutcome::Fail { ref error } if error.starts_with("bad-request"))
    );
    assert_eq!(t.name(), "do");
    assert!(!format!("{t:?}").contains("wrong"));
    assert!(matches!(
        WorkerTarget::new(
            "http://worker.example.com",
            SECRET,
            Backend::D1,
            &schema(),
            None
        ),
        Err(TargetError::InsecureEndpoint)
    ));
    assert!(matches!(
        WorkerTarget::new(
            "https://worker.example.com",
            SECRET,
            Backend::D1,
            &schema(),
            None
        ),
        Err(TargetError::BudgetExhausted(_))
    ));
    let hosted = WorkerTarget::new(
        "https://worker.example.com",
        SECRET,
        Backend::D1,
        &schema(),
        Some(anomaly_adapters::budgets::d1()),
    )
    .unwrap();
    assert!(hosted.capabilities().hosted && hosted.budget().is_some());
    assert_eq!(hosted.name(), "d1");
    // Nothing listens on port 9 of loopback: the request was never sent.
    let dead =
        WorkerTarget::new("http://127.0.0.1:9", SECRET, Backend::D1, &schema(), None).unwrap();
    let mut s = dead.connect(EndpointKind::Primary).await.unwrap();
    assert!(
        matches!(s.execute(&r, Isolation::Serializable).await, TxnOutcome::Fail { ref error } if error.starts_with("connection"))
    );
    assert!(dead.has_sentinel().await.is_err() || !dead.has_sentinel().await.unwrap());
}

#[tokio::test]
async fn statuses_and_bookmarks() {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = Arc::clone(&seen);
    let addr = serve(move |r: Req| {
        let log = Arc::clone(&log);
        async move {
            let body: Value = serde_json::from_slice(&r.body).unwrap();
            let n = {
                let mut l = log.lock().unwrap();
                l.push(body.clone());
                l.len()
            };
            let echo = body["txn"].clone();
            match n {
                1 => (
                    200,
                    json!({"status": "ok", "txn": echo, "error": null, "bookmark": "b1"})
                        .to_string(),
                ),
                2 => (
                    200,
                    json!({"status": "info", "txn": [], "error": "internal", "bookmark": null})
                        .to_string(),
                ),
                3 => (
                    429,
                    json!({"status": "fail", "error": "rate-limited", "txn": [], "bookmark": null})
                        .to_string(),
                ),
                4 => (
                    500,
                    json!({"status": "info", "txn": [], "error": "internal", "bookmark": null})
                        .to_string(),
                ),
                5 => (200, "not json".into()),
                6 => (413, String::new()),
                7 => (404, String::new()),
                8 => (
                    200,
                    json!({"status": "ok", "txn": [], "error": null, "bookmark": null}).to_string(),
                ),
                _ => (400, String::new()),
            }
        }
    })
    .await;
    let t = WorkerTarget::new(
        &format!("http://{addr}/"),
        SECRET,
        Backend::D1,
        &schema(),
        None,
    )
    .unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let txn = [Mop::Ap {
        tbl: 0,
        id: 1,
        tok: 5,
    }];
    let mut outs = Vec::new();
    for _ in 0..9 {
        outs.push(s.execute(&txn, Isolation::Serializable).await);
    }
    assert!(matches!(outs[0], TxnOutcome::Ok(_)));
    assert!(matches!(outs[1], TxnOutcome::Info { ref error, .. } if error == "internal"));
    assert_eq!(
        outs[2],
        TxnOutcome::Fail {
            error: "rate-limited".into()
        }
    );
    assert!(matches!(outs[3], TxnOutcome::Info { ref error, .. } if error == "internal"));
    assert!(matches!(outs[4], TxnOutcome::Info { .. }));
    assert_eq!(
        outs[5],
        TxnOutcome::Fail {
            error: "too-large".into()
        }
    );
    assert_eq!(
        outs[6],
        TxnOutcome::Fail {
            error: "not-found".into()
        }
    );
    assert!(
        matches!(outs[7], TxnOutcome::Info { ref error, .. } if error.contains("result count"))
    );
    assert_eq!(
        outs[8],
        TxnOutcome::Fail {
            error: "bad-request".into()
        }
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0]["bookmark"], Value::Null);
    assert_eq!(seen[1]["bookmark"], json!("b1"));
    assert_eq!(seen[0]["level"], json!("serializable"));
    assert_eq!(seen[0]["backend"], json!("d1"));
}

fn read_one() -> [Mop; 1] {
    [Mop::R {
        tbl: 0,
        id: 1,
        lock: false,
        out: None,
    }]
}

#[tokio::test]
async fn response_bodies_are_capped() {
    // Just under the cap is read; above it, with or without a declared
    // length, the outcome is `info` (the transaction may have committed).
    let cap = anomaly_adapters::http::MAX_RESPONSE_BYTES;
    for (pad, with_length, ok) in [
        (cap - 100, true, true),
        (cap + 1, true, false),
        (cap + 1, false, false),
    ] {
        let addr = support::http::serve_raw(support::http::big_response(pad, with_length)).await;
        let t = WorkerTarget::new(
            &format!("http://{addr}"),
            SECRET,
            Backend::D1,
            &schema(),
            None,
        )
        .unwrap();
        let mut s = t.connect(EndpointKind::Primary).await.unwrap();
        let o = s.execute(&read_one(), Isolation::Serializable).await;
        if ok {
            // The canned body has an empty `txn`: a result-count mismatch.
            assert!(
                matches!(o, TxnOutcome::Info { ref error, .. } if error.contains("result count")),
                "{o:?}"
            );
        } else {
            assert!(
                matches!(o, TxnOutcome::Info { ref error, .. } if error.contains("response above")),
                "{o:?}"
            );
        }
    }
}

#[tokio::test]
async fn quota_exhausted_is_a_distinct_failure() {
    let addr = serve(|_r: Req| async {
        (
            429,
            json!({"status": "fail", "error": "quota-exhausted", "txn": [], "bookmark": null})
                .to_string(),
        )
    })
    .await;
    let t = WorkerTarget::new(
        &format!("http://{addr}"),
        SECRET,
        Backend::Do,
        &schema(),
        None,
    )
    .unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    assert_eq!(
        s.execute(&read_one(), Isolation::Serializable).await,
        TxnOutcome::Fail {
            error: anomaly_adapters::worker::QUOTA_EXHAUSTED.into()
        }
    );
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let hits = Arc::new(Mutex::new(0u32));
    let h = Arc::clone(&hits);
    let other = serve(move |_r: Req| {
        let h = Arc::clone(&h);
        async move {
            *h.lock().unwrap() += 1;
            (200, String::new())
        }
    })
    .await;
    let redirect = Arc::new(
        format!(
            "HTTP/1.1 307 X\r\nLocation: http://{other}/v1/txn\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes(),
    );
    let addr = support::http::serve_raw(redirect).await;
    let t = WorkerTarget::new(
        &format!("http://{addr}"),
        SECRET,
        Backend::Do,
        &schema(),
        None,
    )
    .unwrap();
    let mut s = t.connect(EndpointKind::Primary).await.unwrap();
    let o = s.execute(&read_one(), Isolation::Serializable).await;
    assert!(
        matches!(o, TxnOutcome::Info { ref error, .. } if error == "http 307"),
        "{o:?}"
    );
    assert_eq!(*hits.lock().unwrap(), 0);
}

#[test]
fn backslash_urls_are_hosted() {
    // reqwest would connect to evil.example; it must not count as local.
    assert!(matches!(
        WorkerTarget::new(
            "http://evil.example\\@127.0.0.1:8787",
            SECRET,
            Backend::D1,
            &schema(),
            None
        ),
        Err(TargetError::InsecureEndpoint)
    ));
    assert!(matches!(
        WorkerTarget::new(
            "https://evil.example\\@127.0.0.1:8787",
            SECRET,
            Backend::D1,
            &schema(),
            None
        ),
        Err(TargetError::BudgetExhausted(_))
    ));
}
