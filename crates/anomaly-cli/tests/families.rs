//! `anomaly run` with every workload family against SQLite (family B's
//! setup transaction first, family E routed to the primary), and the
//! evidence commands (`plant`, `differential`, `scenarios`) on small
//! budgets.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

use anomaly_history::io::{Limits, read_history};
use anomaly_history::{Mop, OpType};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let d = p
        .canonicalize()
        .unwrap_or(p)
        .join(".local-data/test/cli-families")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join(".git")).unwrap();
    d
}

fn anomaly(dir: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_anomaly"));
    c.current_dir(dir).args(args);
    for k in ["ANOMALY_PG_URL", "ANOMALY_SQLITE_PATH", "ANOMALY_TURSO_DIR"] {
        c.env_remove(k);
    }
    // The per-user budget directory, kept inside the scratch directory.
    c.env("XDG_STATE_HOME", dir.join(".state"));
    c.output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn last_history(root: &Path) -> anomaly_history::io::History {
    let mut runs: Vec<_> = std::fs::read_dir(root.join("runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !p.ends_with("budget"))
        .collect();
    runs.sort();
    let p = runs.pop().unwrap().join("history.jsonl");
    read_history(&std::fs::read_to_string(p).unwrap(), &Limits::default()).unwrap()
}

#[test]
fn every_family_runs_on_sqlite() {
    let d = root("sqlite");
    std::fs::write(d.join(".env"), "ANOMALY_SQLITE_PATH=db/a.sqlite\n").unwrap();
    let o = anomaly(&d, &["init", "--target", "sqlite"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("anomaly_b0_ix"));
    // Families A and E over A use locking reads, which SQLite refuses.
    for w in ["a", "e"] {
        let o = anomaly(
            &d,
            &[
                "run",
                "--target",
                "sqlite",
                "--workload",
                w,
                "--duration",
                "2s",
            ],
        );
        assert_eq!(o.status.code(), Some(3), "{w}: {}", text(&o));
        assert!(text(&o).contains("not supported"), "{}", text(&o));
    }
    for (w, table) in [
        ("b", "anomaly_b0"),
        ("c", "anomaly_c0"),
        ("e-d", "anomaly_e0"),
        ("d", "anomaly_d0"),
    ] {
        let o = anomaly(
            &d,
            &[
                "run",
                "--target",
                "sqlite",
                "--workload",
                w,
                "--duration",
                "4s",
                "--max-txns",
                "40",
            ],
        );
        assert_eq!(o.status.code(), Some(0), "{w}: {}", text(&o));
        let h = last_history(&d);
        assert_eq!(h.header.tables[0], table);
        assert!(h.ops.iter().any(|o| o.kind == OpType::Ok), "{w}");
        if w == "b" {
            // The setup transaction (inserts from token 1) completes before
            // any other transaction. Other processes may log their
            // invocation first: they wait in the gate.
            let setup = h
                .ops
                .iter()
                .find(|o| {
                    o.txn.iter().all(|m| matches!(m, Mop::Ins { .. }))
                        && matches!(o.txn.first(), Some(Mop::Ins { tok: 1, .. }))
                })
                .unwrap();
            let done = h.ops.iter().find(|o| o.kind != OpType::Invoke).unwrap();
            assert_eq!(done.process, setup.process, "another txn finished first");
            assert!(done.kind == OpType::Ok, "setup did not commit");
        }
    }
    let o = anomaly(
        &d,
        &[
            "run",
            "--target",
            "sqlite",
            "--workload",
            "c",
            "--duration",
            "2s",
            "--max-txns",
            "10",
            "--unindexed",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(last_history(&d).header.indexed.len(), 0);
}

#[test]
fn evidence_commands_on_small_budgets() {
    let d = root("evidence");
    let o = anomaly(
        &d,
        &[
            "plant", "--seeds", "1", "--budget", "30", "--only", "B6", "--out", "planted",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(d.join("planted/results.json").exists());
    assert!(d.join("planted/timings.json").exists());
    let o = anomaly(
        &d,
        &[
            "differential",
            "--seeds",
            "1",
            "--budget",
            "15",
            "--out",
            "diff",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("disagreements"));
    let o = anomaly(&d, &["scenarios", "--out", "scen"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let idx = std::fs::read_to_string(d.join("scen/index.json")).unwrap();
    assert!(idx.contains("lost-update"));
}
