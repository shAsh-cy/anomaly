//! Runner behaviour against an in-memory fake target: refusals, budgets,
//! pacing, timeouts recorded as `info`, retries with fresh tokens,
//! endpoint hops, retention and the nemesis loop.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

use anomaly_faultproxy::FaultProxy;
use anomaly_history::io::{Limits, read_history};
use anomaly_history::{Family, Header, Mop, OpType};
use anomaly_runner::{
    CostModel, Fault, FaultPlan, ListAppendSource, Nemesis, ProxyNemesis, Retention, RunConfig,
    RunnerError, TimeoutFault, run,
};
use anomaly_target::{
    BoxFuture, Budget, BudgetPeriod, Capabilities, EndpointKind, Isolation, MopKind, Session,
    Target, TargetError, TxnOutcome,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fake {
    caps: Capabilities,
    budget: Option<Budget>,
    sentinel: bool,
    delay: Duration,
    fail_first: AtomicU32,
    fail_error: &'static str,
    tables_created: Mutex<Vec<String>>,
}

impl Fake {
    fn new() -> Self {
        Fake {
            caps: Capabilities {
                ops: vec![MopKind::R, MopKind::Ap, MopKind::Ins],
                levels: vec![Isolation::Serializable],
                endpoints: vec![EndpointKind::Primary],
                interactive: true,
                hosted: false,
            },
            budget: None,
            sentinel: true,
            delay: Duration::ZERO,
            fail_first: AtomicU32::new(0),
            fail_error: "serialization-failure: fake",
            tables_created: Mutex::default(),
        }
    }
}

struct FakeSession {
    target: Arc<Fake>,
    ep: EndpointKind,
}

impl Session for FakeSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], _level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(async move {
            tokio::time::sleep(self.target.delay).await;
            if self
                .target
                .fail_first
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
            {
                return TxnOutcome::Fail {
                    error: self.target.fail_error.into(),
                };
            }
            let done = txn
                .iter()
                .cloned()
                .map(|m| match m {
                    Mop::R { tbl, id, lock, .. } => Mop::R {
                        tbl,
                        id,
                        lock,
                        out: Some(vec![]),
                    },
                    other => other,
                })
                .collect();
            TxnOutcome::Ok(done)
        })
    }

    fn endpoint(&self) -> EndpointKind {
        self.ep
    }
}

/// `Target` for a shared fake.
struct Shared(Arc<Fake>);

impl Target for Shared {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn capabilities(&self) -> &Capabilities {
        &self.0.caps
    }
    fn budget(&self) -> Option<&Budget> {
        self.0.budget.as_ref()
    }
    fn init<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            self.0
                .tables_created
                .lock()
                .unwrap()
                .extend(tables.iter().cloned());
            Ok(())
        })
    }
    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        Box::pin(async move { Ok(self.0.sentinel) })
    }
    fn connect(&self, ep: EndpointKind) -> BoxFuture<'_, Result<Box<dyn Session>, TargetError>> {
        Box::pin(async move {
            Ok(Box::new(FakeSession {
                target: Arc::clone(&self.0),
                ep,
            }) as Box<dyn Session>)
        })
    }
    fn teardown<'a>(&'a self, _tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async { Ok(()) })
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("anomaly-runner-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn config(dir: &Path) -> RunConfig {
    RunConfig {
        header: Header {
            v: anomaly_history::HISTORY_VERSION,
            workload: Family::D,
            tables: vec!["anomaly_t0".into()],
            indexed: vec![],
            target: "fake-ser".into(),
            seed: 3,
            profile: None,
        },
        level: Isolation::Serializable,
        processes: 3,
        duration: Duration::from_secs(5),
        max_txns: Some(60),
        txn_timeout: Duration::from_secs(5),
        faults: FaultPlan::default(),
        runs_dir: dir.join("runs"),
        budget_dir: dir.join("runs/budget"),
        repo_root: dir.to_path_buf(),
        retention: Retention::default(),
        cost: CostModel::default(),
        keep_tables: false,
    }
}

fn target(f: Fake) -> (Arc<Fake>, Arc<dyn Target>) {
    let f = Arc::new(f);
    (Arc::clone(&f), Arc::new(Shared(f)))
}

fn src() -> ListAppendSource {
    ListAppendSource::new(3, 1, 4, None)
}

fn history(path: &Path) -> anomaly_history::io::History {
    read_history(&std::fs::read_to_string(path).unwrap(), &Limits::default()).unwrap()
}

#[tokio::test]
async fn records_a_parseable_history_and_metadata() {
    let dir = tmp("basic");
    let (fake, t) = target(Fake::new());
    let s = run(t, src(), config(&dir), None).await.unwrap();
    assert_eq!(s.counts.invoke, 60);
    assert_eq!(s.counts.ok, 60);
    assert_eq!(s.stop_reason, "transaction limit reached");
    let h = history(&s.history);
    assert_eq!(h.ops.len(), 120);
    assert!(
        h.ops
            .windows(2)
            .all(|w| w[0].time <= w[1].time && w[0].index + 1 == w[1].index)
    );
    assert!(
        h.ops
            .iter()
            .all(|o| o.endpoint.as_deref() == Some("primary"))
    );
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(s.dir.join("run.json")).unwrap()).unwrap();
    assert_eq!(meta["target"], "fake");
    assert_eq!(meta["counts"]["ok"], 60);
    assert!(meta["budget"].is_null());
    assert_eq!(
        *fake.tables_created.lock().unwrap(),
        vec!["anomaly_t0".to_string()]
    );
}

#[tokio::test]
async fn history_size_cap_stops_the_run() {
    let dir = tmp("sizecap");
    let (_, t) = target(Fake::new());
    let mut c = config(&dir);
    c.max_txns = None;
    c.duration = Duration::from_secs(30);
    c.retention.max_bytes = 4096;
    let s = run(t, src(), c, None).await.unwrap();
    assert_eq!(s.stop_reason, "history size cap reached");
    let len = std::fs::metadata(&s.history).unwrap().len();
    // Each process may finish the transaction it is in after the cap.
    assert!((4096..16 * 1024).contains(&len), "history is {len} bytes");
    let h = history(&s.history);
    assert_ne!(h.ops.len(), 0);
}

#[tokio::test]
async fn refusals() {
    let dir = tmp("refuse");
    let (_, t) = target(Fake {
        sentinel: false,
        ..Fake::new()
    });
    assert!(matches!(
        run(t, src(), config(&dir), None).await,
        Err(RunnerError::NoSentinel)
    ));
    let (_, t) = target(Fake::new());
    let mut cfg = config(&dir);
    cfg.level = Isolation::ReadCommitted;
    assert!(matches!(
        run(t, src(), cfg, None).await,
        Err(RunnerError::Unsupported(_))
    ));
    let mut hosted = Fake::new();
    hosted.caps.hosted = true;
    let (_, t) = target(hosted);
    assert!(matches!(
        run(t, src(), config(&dir), None).await,
        Err(RunnerError::Budget(_))
    ));
    let mut noap = Fake::new();
    noap.caps.ops = vec![MopKind::Ins];
    let (_, t) = target(noap);
    assert!(matches!(
        run(t, src(), config(&dir), None).await,
        Err(RunnerError::Unsupported(_))
    ));
    // A tracked .env stops everything before any connection.
    let repo = tmp("refuse-git");
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    std::fs::write(repo.join(".env"), "X=1\n").unwrap();
    git(&["add", "-f", ".env"]);
    let (_, t) = target(Fake::new());
    let mut cfg = config(&dir);
    cfg.repo_root = repo;
    assert!(matches!(
        run(t, src(), cfg, None).await,
        Err(RunnerError::EnvTracked)
    ));
}

fn budget(rows: u64) -> Budget {
    Budget {
        period: BudgetPeriod::Day,
        rows_written: Some(rows),
        requests: Some(1000),
        milli_cu_hours: Some(1000),
        egress_bytes: Some(1 << 30),
        max_tps: 100.0,
    }
}

#[tokio::test]
async fn budget_stops_the_run_and_persists() {
    let dir = tmp("budget");
    let mut f = Fake::new();
    f.caps.hosted = true;
    f.budget = Some(budget(20));
    let (_, t) = target(f);
    let mut cfg = config(&dir);
    cfg.max_txns = None;
    cfg.cost = CostModel {
        milli_cu: 1000,
        ..CostModel::default()
    };
    let start = std::time::Instant::now();
    let s = run(Arc::clone(&t), src(), cfg.clone(), None).await.unwrap();
    assert!(s.stop_reason.starts_with("budget"), "{}", s.stop_reason);
    let used = s.usage.unwrap();
    assert!(used.rows_written >= 10 && used.requests >= 10);
    // 100 transactions per second at most.
    assert!(
        start.elapsed()
            >= Duration::from_millis(u64::from(u32::try_from(s.counts.invoke).unwrap()) * 9)
    );
    let ledger: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("runs/budget/fake.json")).unwrap())
            .unwrap();
    // Inserts reserve their cleanup delete: the limit is never passed.
    assert!(ledger["usage"]["rows_written"].as_u64().unwrap() <= 20);
    assert_eq!(ledger["runs"].as_array().unwrap().len(), 1);
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(s.dir.join("run.json")).unwrap()).unwrap();
    assert!(meta["budget"]["run"]["rows_written"].as_u64().unwrap() > 0);
    // The next run either refuses to start or stops at the budget, and
    // the period total still stays within the limit.
    match run(t, src(), cfg, None).await {
        Err(RunnerError::Budget(_)) => {}
        Ok(s) => assert!(s.stop_reason.starts_with("budget"), "{}", s.stop_reason),
        Err(e) => panic!("{e}"),
    }
    let ledger: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("runs/budget/fake.json")).unwrap())
            .unwrap();
    assert!(ledger["usage"]["rows_written"].as_u64().unwrap() <= 20);
}

#[tokio::test]
async fn cleanup_rows_are_reserved_before_inserts() {
    // Ten inserts at two rows each (write plus cleanup) fill a budget of
    // 20; before, cleanup was charged after the check and overran it.
    let dir = tmp("cleanup");
    let mut f = Fake::new();
    f.caps.hosted = true;
    f.budget = Some(budget(20));
    let (_, t) = target(f);
    let mut cfg = config(&dir);
    cfg.max_txns = None;
    cfg.processes = 1;
    let s = run(t, ListAppendSource::new(3, 1, 30, None), cfg, None)
        .await
        .unwrap();
    assert!(s.stop_reason.starts_with("budget"), "{}", s.stop_reason);
    let used = s.usage.unwrap();
    assert_eq!(used.rows_written, 20);
    assert_eq!(s.counts.ok, 10);
}

#[tokio::test]
async fn a_second_concurrent_run_is_refused() {
    let dir = tmp("concurrent");
    let mut f = Fake::new();
    f.caps.hosted = true;
    f.budget = Some(budget(1000));
    let (_, t) = target(f);
    let cfg = config(&dir);
    let now = anomaly_runner::clock::UtcStamp::now();
    let held =
        anomaly_runner::ledger::Ledger::open(&cfg.budget_dir, "fake", &budget(1000), &now, "other")
            .unwrap();
    match run(Arc::clone(&t), src(), cfg.clone(), None).await {
        Err(RunnerError::Budget(m)) => assert!(m.contains("fake.lock"), "{m}"),
        other => panic!("{other:?}"),
    }
    drop(held);
    assert!(run(t, src(), cfg, None).await.is_ok());
}

#[tokio::test]
async fn worker_quota_exhausted_stops_the_run() {
    let dir = tmp("quota");
    let (_, t) = target(Fake {
        fail_first: AtomicU32::new(1000),
        fail_error: "quota-exhausted",
        ..Fake::new()
    });
    let mut cfg = config(&dir);
    cfg.faults.retries = 3;
    let s = run(t, src(), cfg, None).await.unwrap();
    assert!(s.stop_reason.contains("daily quota"), "{}", s.stop_reason);
    assert!(s.counts.fail <= 3 && s.counts.ok == 0);
}

#[tokio::test]
async fn timeouts_are_info_and_retire_the_process() {
    let dir = tmp("timeout");
    let (_, t) = target(Fake {
        delay: Duration::from_millis(200),
        ..Fake::new()
    });
    let mut cfg = config(&dir);
    cfg.max_txns = Some(6);
    cfg.txn_timeout = Duration::from_millis(20);
    let s = run(t, src(), cfg, None).await.unwrap();
    assert_eq!(s.counts.info, 6);
    let h = history(&s.history);
    let infos: Vec<_> = h.ops.iter().filter(|o| o.kind == OpType::Info).collect();
    assert!(
        infos
            .iter()
            .all(|o| o.error.as_deref().unwrap().starts_with("timeout"))
    );
    assert!(
        h.ops.iter().any(|o| o.process >= 3),
        "processes were not retired"
    );
    let mut cfg = config(&dir);
    cfg.max_txns = Some(30);
    cfg.faults.timeout = Some(TimeoutFault {
        percent: 100,
        max_ms: 0,
    });
    let (_, t) = target(Fake {
        delay: Duration::from_millis(300),
        ..Fake::new()
    });
    assert_eq!(run(t, src(), cfg, None).await.unwrap().counts.info, 30);
}

#[tokio::test]
async fn retries_use_fresh_tokens() {
    let dir = tmp("retry");
    let (_, t) = target(Fake {
        fail_first: AtomicU32::new(3),
        ..Fake::new()
    });
    let mut cfg = config(&dir);
    cfg.processes = 1;
    cfg.max_txns = Some(2);
    cfg.faults.retries = 3;
    let s = run(t, src(), cfg, None).await.unwrap();
    assert_eq!(s.counts.fail, 3);
    assert_eq!(s.counts.ok, 2);
    let h = history(&s.history);
    let toks: Vec<u64> = h
        .ops
        .iter()
        .filter(|o| o.kind == OpType::Invoke)
        .flat_map(|o| o.txn.iter().filter_map(Mop::written_token))
        .collect();
    let unique: std::collections::HashSet<_> = toks.iter().collect();
    assert_eq!(unique.len(), toks.len(), "a retry reused a token");
}

struct Counting(AtomicU32);

impl Nemesis for Counting {
    fn inject<'a>(&'a self, _f: &'a Fault) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok("done".into())
        })
    }
}

#[tokio::test]
async fn hops_nemesis_and_retention() {
    let dir = tmp("hops");
    for i in 0..25 {
        std::fs::create_dir_all(dir.join(format!("runs/20200101T0000{i:02}Z-old"))).unwrap();
    }
    let mut f = Fake {
        delay: Duration::from_millis(5),
        ..Fake::new()
    };
    f.caps.endpoints = vec![EndpointKind::Primary, EndpointKind::Pooler];
    let (_, t) = target(f);
    let mut cfg = config(&dir);
    cfg.max_txns = None;
    cfg.duration = Duration::from_millis(600);
    cfg.faults = FaultPlan {
        hop_every: 2,
        nemesis: vec![Fault::ProxyReset, Fault::KillEngine],
        interval_ms: 40,
        ..FaultPlan::default()
    };
    let nem = Arc::new(Counting(AtomicU32::new(0)));
    let s = run(t, src(), cfg, Some(nem.clone() as Arc<dyn Nemesis>))
        .await
        .unwrap();
    assert_eq!(s.stop_reason, "duration reached");
    let h = history(&s.history);
    assert!(
        h.ops
            .iter()
            .any(|o| o.endpoint.as_deref() == Some("pooler"))
    );
    assert!(nem.0.load(Ordering::SeqCst) >= 2);
    assert_eq!(s.faults.len(), nem.0.load(Ordering::SeqCst) as usize);
    let kept = std::fs::read_dir(dir.join("runs")).unwrap().count();
    assert!(kept <= 20, "retention kept {kept}");
}

#[tokio::test]
async fn proxy_nemesis_against_an_echo_server() {
    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up = echo.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = echo.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    let proxy = Arc::new(
        FaultProxy::start("127.0.0.1:0".parse().unwrap(), up, 1)
            .await
            .unwrap(),
    );
    let n = ProxyNemesis::new(Arc::clone(&proxy));
    assert!(
        n.inject(&Fault::ProxyReset)
            .await
            .unwrap()
            .contains("no connection")
    );
    let _c = tokio::net::TcpStream::connect(proxy.addr()).await.unwrap();
    for _ in 0..50 {
        if !proxy.connections().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        n.inject(&Fault::ProxyReset)
            .await
            .unwrap()
            .starts_with("reset")
    );
    assert!(
        n.inject(&Fault::ProxyDelay {
            delay_ms: 1,
            hold_ms: 10
        })
        .await
        .is_ok()
    );
    assert!(n.inject(&Fault::ProxyDrop { hold_ms: 10 }).await.is_ok());
    assert!(n.inject(&Fault::TerminateBackend).await.is_err());
}
