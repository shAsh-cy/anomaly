use super::*;
use crate::elle_session::{STDERR_KEEP, drain, find_outside_strings, parse_reply, valid_heap};
use crate::plant::config::{self, Config, WorkloadKey};
use anomaly_refdb::Level;
use serde_json::json;

fn scratch(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("anomaly-elle-{tag}-{}", std::process::id()))
}

fn history(level: Level, seed: u64, budget: u64) -> anomaly_history::io::History {
    config::run(
        Config {
            level,
            workload: WorkloadKey("d"),
        },
        None,
        seed,
        budget,
    )
}

#[test]
fn parses_replies() {
    let v = json!({"id": 1, "valid": "false", "anomaly_types": ["G2-item", "G0", "G0"],
                   "not": ["repeatable-read"], "also_not": ["serializable"], "ms": 3.5});
    let mut v = v;
    v["models"] = json!({"read-committed": {"valid": "true", "anomaly_types": []},
                         "serializable": {"valid": "false", "anomaly_types": ["G2-item"]},
                         "x": {"valid": "unknown"}, "y": {}});
    let r = parse_reply(&v, 1.0);
    let st: Vec<ExtStatus> = r.models.iter().map(|(_, v)| v.status).collect();
    assert_eq!(
        st,
        [
            ExtStatus::Valid,
            ExtStatus::Invalid,
            ExtStatus::Unknown,
            ExtStatus::Error
        ]
    );
    assert_eq!(r.models[1].1.anomalies, vec!["G2-item"]);
    assert_eq!(r.verdict.status, ExtStatus::Invalid);
    assert_eq!(r.verdict.anomalies, vec!["G0", "G2-item"]);
    assert_eq!(r.not, vec!["repeatable-read"]);
    assert_eq!(r.also_not, vec!["serializable"]);
    assert_eq!(r.elle_ms, Some(3.5));
    for (word, st) in [("true", ExtStatus::Valid), ("unknown", ExtStatus::Unknown)] {
        assert_eq!(parse_reply(&json!({"valid": word}), 0.0).verdict.status, st);
    }
    let e = parse_reply(&json!({"error": "boom"}), 0.0);
    assert_eq!(
        (e.verdict.status, e.verdict.note.as_str()),
        (ExtStatus::Error, "boom")
    );
    assert_eq!(
        parse_reply(&json!({}), 0.0).verdict.status,
        ExtStatus::Error
    );
    assert_eq!(
        start_status("java.lang.OutOfMemoryError: Java heap space"),
        ExtStatus::OutOfMemory
    );
    assert_eq!(start_status("other"), ExtStatus::Error);
}

#[test]
fn strips_index() {
    let e = "{:index 0, :type :invoke, :f :txn, :value [[:r 1 nil]]}\n{:index 12, :type :ok, :error \":index 3\"}\n";
    assert_eq!(
        without_index(e),
        "{:type :invoke, :f :txn, :value [[:r 1 nil]]}\n{:type :ok, :error \":index 3\"}\n"
    );
    assert_eq!(without_index("{:index x}"), "{:index x}");
    assert_eq!(without_index("{:a 1 :index 7}"), "{:a 1 }");
    assert_eq!(
        find_outside_strings("\"\\\":index 1\" :index 2", ":index"),
        Some(13)
    );
}

#[test]
fn config_and_heap_sizes() {
    for ok in ["1g", "512m", "64M", "1048576"] {
        assert!(valid_heap(ok), "{ok}");
    }
    for bad in ["", "g", "1gg", "-1g", "1 g", "1t"] {
        assert!(!valid_heap(bad), "{bad}");
    }
    let c = ElleConfig::default();
    assert_eq!(c.to_json()["heap"], "1g");
    assert_eq!(c.to_json()["cycle_search_timeout_ms"], 1000);
    let e = ElleConfig::from_env();
    assert!(valid_heap(&e.heap) && e.timeout > Duration::ZERO);
}

#[test]
fn stderr_tail_is_bounded() {
    let buf = Mutex::new(String::new());
    let big = "é".repeat(3 * STDERR_KEEP);
    drain(big.as_bytes(), &buf);
    let b = buf.into_inner().unwrap();
    assert!(b.len() <= 2 * STDERR_KEEP + 4096 && b.ends_with('é'));
}

/// With the real jar: verdicts, the pool, timeouts, out-of-memory and
/// cold timing. Skipped (with a message) when `ANOMALY_ELLE_JAR` is unset.
#[test]
fn real_elle() {
    let dir = scratch("real");
    let Some(elle) = Elle::find(&dir) else {
        eprintln!("real_elle skipped: ANOMALY_ELLE_JAR unset");
        return;
    };
    assert!(elle.version().starts_with("elle-cli commit"));
    assert!(format!("{elle:?}").contains("Elle"));
    // Strict 2PL histories are serializable; snapshot isolation seed 1 has
    // a G2-item that Elle reports against serializable.
    let ok = elle.check(
        &history(Level::StrictTwoPhaseLocking, 0, 40),
        "serializable",
    );
    assert_eq!(ok.status, ExtStatus::Valid, "{ok:?}");
    let si = history(Level::SnapshotIsolation, 1, 100);
    let bad = elle.check_full(&si, "serializable");
    assert_eq!(bad.verdict.status, ExtStatus::Invalid, "{bad:?}");
    assert!(!bad.verdict.anomalies.is_empty() && bad.elle_ms.is_some());
    assert!(
        bad.not
            .iter()
            .chain(&bad.also_not)
            .any(|m| m == "serializable")
    );
    assert_eq!(elle.pool.lock().unwrap().len(), 1, "the JVM is reused");
    // Verdicts derived per group equal separate runs per model.
    let models = crate::enumerate_cmd::MODELS;
    for (m, v) in elle.check_models(&si, &models) {
        assert_eq!(v.status, elle.check(&si, &m).status, "{m}");
    }
    let warm = elle.time_one(&si, "serializable", false);
    assert_eq!(warm.status, ExtStatus::Invalid);
    let cold = elle.time_one(&si, "serializable", true);
    assert_eq!(cold.status, ExtStatus::Invalid);
    assert!(cold.wall > warm.wall);
    // A bad option is an error and keeps the JVM.
    let e = elle.check_file(
        &dir.join("none.edn"),
        &["--model".into(), "list-append".into()],
    );
    assert_eq!(e.verdict.status, ExtStatus::Error);
    // A zero timeout cannot be met: the JVM is killed, the next call
    // starts a new one.
    let elle = elle.with_config(ElleConfig {
        timeout: Duration::ZERO,
        ..ElleConfig::default()
    });
    assert_eq!(elle.check(&si, "serializable").status, ExtStatus::Timeout);
    assert!(elle.pool.lock().unwrap().is_empty());
    drop(elle);
    let tiny = Elle::find(&dir).unwrap().with_config(ElleConfig {
        heap: "24m".into(),
        ..ElleConfig::default()
    });
    let v = tiny.check(
        &history(Level::SnapshotIsolation, 2, 3000),
        "strict-serializable",
    );
    assert_eq!(v.status, ExtStatus::OutOfMemory, "{v:?}");
    drop(tiny);
    let _ = std::fs::remove_dir_all(dir);
}
