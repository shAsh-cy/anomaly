//! The `anomaly` binary end to end: check and explain, placeholders,
//! init and run against SQLite, Turso (in process, MVCC and the killable
//! child process) and a PostgreSQL REPEATABLE READ smoke run with faults.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

use anomaly_history::io::{Limits, read_history};
use anomaly_history::{Anomaly, AnomalyClass, NonCycle, OpType, Report, TxnRef};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    p.canonicalize().unwrap_or(p)
}

/// A fake repository root (a `.git` directory, not a repository) so runs
/// and budgets stay inside the scratch directory.
fn root(name: &str) -> PathBuf {
    let d = repo().join(".local-data/test/cli").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join(".git")).unwrap();
    d
}

fn anomaly(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_anomaly"));
    c.current_dir(dir).args(args);
    for k in [
        "ANOMALY_PG_URL",
        "ANOMALY_SQLITE_PATH",
        "ANOMALY_TURSO_DIR",
        "WORKER_URL",
        "WORKER_SECRET",
        "NEON_DIRECT_URL",
        "TURSO_URL",
    ] {
        c.env_remove(k);
    }
    // The per-user budget directory, kept inside the scratch directory.
    c.env("XDG_STATE_HOME", dir.join(".state"));
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

const HISTORY: &str = concat!(
    r#"{"v":2,"workload":"d","tables":["anomaly_t0"],"indexed":[],"target":"x","seed":1}"#,
    "\n",
    r#"{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{"f":"ap","tbl":0,"id":1,"tok":5}]}"#,
    "\n",
    r#"{"index":1,"process":0,"session":0,"type":"ok","time":2,"txn":[{"f":"ap","tbl":0,"id":1,"tok":5}]}"#,
    "\n"
);

#[test]
fn check_explain_and_placeholders() {
    let d = root("check");
    std::fs::write(d.join("h.jsonl"), HISTORY).unwrap();
    let o = anomaly(&d, &["check", "h.jsonl", "--model", "serializable"], &[]);
    // One committed append: consistent with every model.
    assert_eq!(code(&o), 0, "{}", text(&o));
    assert!(text(&o).contains("serializable"));
    // Lifting the size limits for a trusted history gives the same verdict.
    let o = anomaly(&d, &["check", "h.jsonl", "--no-size-limit"], &[]);
    assert_eq!(code(&o), 0, "{}", text(&o));
    let o = anomaly(
        &d,
        &["check", "h.jsonl", "--json", "--budget-ms", "100"],
        &[],
    );
    let mut r: Report = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r.counts.ops, 2);
    std::fs::write(d.join("bad.jsonl"), "{nope").unwrap();
    assert_eq!(code(&anomaly(&d, &["check", "bad.jsonl"], &[])), 3);
    assert_eq!(code(&anomaly(&d, &["check", "missing.jsonl"], &[])), 3);
    r.anomalies.push(Anomaly {
        id: 4,
        class: AnomalyClass::Single {
            which: NonCycle::G1a,
        },
        name: "G1a".into(),
        txns: vec![TxnRef {
            txn: 0,
            process: 0,
            session: 0,
            invoke: 0,
            complete: Some(1),
        }],
        edges: vec![],
        detail: "aborted read".into(),
    });
    std::fs::write(d.join("r.json"), serde_json::to_string(&r).unwrap()).unwrap();
    let o = anomaly(&d, &["explain", "r.json", "4"], &[]);
    assert_eq!(code(&o), 0, "{}", text(&o));
    assert!(
        text(&o).contains("G1a") && text(&o).contains("T0") && text(&o).contains("aborted read")
    );
    assert_eq!(code(&anomaly(&d, &["explain", "r.json", "9"], &[])), 3);
    let o = anomaly(&d, &["convert", "h.jsonl", "--to", "elle"], &[]);
    assert_eq!(code(&o), 0, "{}", text(&o));
    // The append is never read, so the export drops it (see convert_cmd).
    assert!(String::from_utf8_lossy(&o.stdout).contains(":type :ok"));
    let o = anomaly(
        &d,
        &["convert", "h.jsonl", "--to", "register", "-o", "h.reg"],
        &[],
    );
    assert_eq!(code(&o), 0, "{}", text(&o));
    assert!(d.join("h.reg").exists());
    assert_eq!(
        code(&anomaly(&d, &["convert", "h.jsonl", "--to", "x"], &[])),
        3
    );
    let o = anomaly(&d, &["enumerate", "--preset", "deletes", "--json"], &[]);
    assert_eq!(code(&o), 0, "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["violations"], 0);
    let o = anomaly(&d, &["enumerate", "--random", "20"], &[]);
    assert_eq!(code(&o), 0, "{}", text(&o));
    assert!(text(&o).contains("soundness violations: 0"));
    assert_eq!(code(&anomaly(&d, &["enumerate", "--preset", "x"], &[])), 3);
}

fn last_run(root: &Path) -> PathBuf {
    let mut runs: Vec<_> = std::fs::read_dir(root.join("runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !p.ends_with("budget"))
        .collect();
    runs.sort();
    runs.pop().unwrap()
}

fn history_of(run: &Path) -> anomaly_history::io::History {
    read_history(
        &std::fs::read_to_string(run.join("history.jsonl")).unwrap(),
        &Limits::default(),
    )
    .unwrap()
}

#[test]
fn sqlite_init_run_and_refusals() {
    let d = root("sqlite");
    std::fs::write(
        d.join(".env"),
        "# local only\nANOMALY_SQLITE_PATH=db/anomaly.sqlite\n",
    )
    .unwrap();
    let o = anomaly(
        &d,
        &[
            "run",
            "--target",
            "sqlite",
            "--workload",
            "d",
            "--duration",
            "2s",
        ],
        &[],
    );
    assert_eq!(code(&o), 3);
    assert!(text(&o).contains("sentinel"), "{}", text(&o));
    let o = anomaly(&d, &["init", "--target", "sqlite"], &[]);
    assert_eq!(code(&o), 0, "{}", text(&o));
    let o = anomaly(
        &d,
        &[
            "run",
            "--target",
            "sqlite",
            "--workload",
            "d",
            "--duration",
            "5s",
            "--max-txns",
            "80",
            "--faults",
            "retry,timeout",
        ],
        &[],
    );
    assert_eq!(code(&o), 0, "{}", text(&o));
    let h = history_of(&last_run(&d));
    assert_eq!(h.header.target, "sqlite-ser");
    assert!(h.ops.iter().filter(|o| o.kind == OpType::Ok).count() > 10);
    assert!(last_run(&d).join("report.json").exists());
    assert!(
        !d.join("findings").exists(),
        "local runs write no private findings"
    );
}

#[test]
fn refusals_and_secrets() {
    let d = root("refuse");
    for (args, needle) in [
        (
            vec!["run", "--target", "sqlite", "--workload", "x"],
            "unknown workload",
        ),
        (vec!["bench", "--families", "b"], "unknown bench family"),
        (
            vec![
                "run",
                "--target",
                "sqlite",
                "--workload",
                "d",
                "--level",
                "rc",
            ],
            "unsupported",
        ),
        (
            vec![
                "run",
                "--target",
                "sqlite",
                "--workload",
                "d",
                "--faults",
                "bogus",
            ],
            "unknown fault",
        ),
        (
            vec!["run", "--target", "nope", "--workload", "d"],
            "unknown target",
        ),
        (
            vec!["run", "--target", "d1", "--workload", "d"],
            "WORKER_URL is not set",
        ),
        (
            vec![
                "run",
                "--target",
                "d1",
                "--workload",
                "d",
                "--faults",
                "kill",
            ],
            "local-only",
        ),
        (
            vec![
                "run",
                "--target",
                "sqlite",
                "--workload",
                "d",
                "--faults",
                "reset",
            ],
            "proxy faults",
        ),
    ] {
        let o = anomaly(&d, &args, &[]);
        assert_eq!(code(&o), 3, "{args:?}");
        assert!(text(&o).contains(needle), "{args:?}: {}", text(&o));
    }
    let o = anomaly(
        &d,
        &["init", "--target", "d1"],
        &[
            ("WORKER_URL", "http://worker.example.com"),
            ("WORKER_SECRET", "s3cret-value"),
        ],
    );
    assert_eq!(code(&o), 3);
    assert!(
        text(&o).contains("TLS") && !text(&o).contains("s3cret"),
        "{}",
        text(&o)
    );
}

#[test]
fn turso_in_process_mvcc_and_child_with_kill() {
    let d = root("turso");
    let dir = d.join("tdb");
    let env = [("ANOMALY_TURSO_DIR", dir.to_str().unwrap())];
    for (target, level) in [
        ("turso", "ser"),
        ("turso-mvcc", "si"),
        ("turso-child", "ser"),
    ] {
        assert_eq!(
            code(&anomaly(&d, &["init", "--target", target], &env)),
            0,
            "init {target}"
        );
        let o = anomaly(
            &d,
            &[
                "run",
                "--target",
                target,
                "--workload",
                "d",
                "--level",
                level,
                "--duration",
                "3s",
                "--max-txns",
                "60",
            ],
            &env,
        );
        assert_eq!(code(&o), 0, "{target}: {}", text(&o));
        assert!(
            history_of(&last_run(&d))
                .ops
                .iter()
                .any(|o| o.kind == OpType::Ok)
        );
    }
    let o = anomaly(
        &d,
        &[
            "run",
            "--target",
            "turso-child",
            "--workload",
            "d",
            "--duration",
            "4s",
            "--faults",
            "kill",
            "--processes",
            "3",
        ],
        &env,
    );
    assert_eq!(code(&o), 0, "{}", text(&o));
    let run = last_run(&d);
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(run.join("run.json")).unwrap()).unwrap();
    let kills = meta["faults"].as_array().unwrap();
    assert!(
        !kills.is_empty() && kills.iter().all(|k| k["ok"] == true),
        "{meta}"
    );
    let h = history_of(&run);
    assert!(
        h.ops.iter().filter(|o| o.kind == OpType::Ok).count() > 5,
        "engine did not come back after kills"
    );
}

/// Stops the cluster in a data directory when dropped, also when an
/// assertion fails, so a failed test leaves nothing running.
struct StopCluster(PathBuf, PathBuf);

impl Drop for StopCluster {
    fn drop(&mut self) {
        if self.1.join("postmaster.pid").exists() {
            let _ = Command::new(&self.0)
                .args(["stop", "-m", "fast", "-D"])
                .arg(&self.1)
                .output();
        }
    }
}

#[test]
fn postgres_repeatable_read_smoke_with_faults() {
    let Some(bin) = std::env::var_os("ANOMALY_PG_BIN") else {
        eprintln!("skipping: ANOMALY_PG_BIN is not set");
        return;
    };
    // The scratch directory is its own checkout (it has a `.git`), so the
    // CLI starts a cluster inside it (ADR 0014); restarts never disturb
    // other test binaries. The test stops that cluster at the end.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let d = root("pg");
    let _stop = StopCluster(
        Path::new(&bin).join("pg_ctl"),
        d.join(".local-data/pg/main"),
    );
    let env: [(&str, &str); 0] = [];
    assert_eq!(
        code(&anomaly(&d, &["init", "--target", "postgres"], &env)),
        0
    );
    let o = anomaly(
        &d,
        &[
            "run",
            "--target",
            "postgres",
            "--workload",
            "d",
            "--level",
            "rr",
            "--duration",
            "30s",
            "--max-txns",
            "200",
        ],
        &env,
    );
    assert_eq!(code(&o), 0, "{}", text(&o));
    // Bounded by transactions, not time, so a loaded host (where more
    // transactions overlap and fail serialization) still commits enough.
    let h = history_of(&last_run(&d));
    assert_eq!(h.header.target, "postgres-rr");
    let oks = h.ops.iter().filter(|o| o.kind == OpType::Ok).count();
    assert!(oks > 20, "only {oks} committed");
    let o = anomaly(
        &d,
        &[
            "run",
            "--target",
            "postgres",
            "--workload",
            "d",
            "--level",
            "ser",
            "--duration",
            "5s",
            "--faults",
            "terminate,reset,delay,restart,retry,hop",
        ],
        &env,
    );
    assert_eq!(code(&o), 0, "{}", text(&o));
    let run = last_run(&d);
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(run.join("run.json")).unwrap()).unwrap();
    assert!(meta["faults"].as_array().unwrap().len() >= 2, "{meta}");
    let h = history_of(&run);
    assert!(h.ops.iter().any(|o| o.kind == OpType::Ok));
    let c = rt
        .block_on(anomaly_adapters::pg::local::open_default(
            Path::new(&bin),
            &d,
            "main",
        ))
        .unwrap()
        .cluster;
    assert!(rt.block_on(c.is_running()));
    rt.block_on(c.stop()).unwrap();
}
