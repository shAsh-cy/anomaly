//! `anomaly bench` end to end at a tiny size with the guard off (smoke):
//! the output file holds every field the generated document reads.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn smoke_bench_writes_a_complete_file() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local-data/test/bench")
        .join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&dir);
    let out = dir.join("b.json");
    let o = Command::new(env!("CARGO_BIN_EXE_anomaly"))
        .args([
            "bench",
            "--sizes",
            "300",
            "--runs",
            "2",
            "--families",
            "a,d",
            "--smoke",
        ])
        .arg("--data")
        .arg(dir.join("data"))
        .arg("--out")
        .arg(&out)
        .args(["--adya-timeout", "60"])
        .env_remove("ANOMALY_ELLE_JAR")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(v["schema"], 2);
    assert_eq!(v["smoke"], true);
    assert_eq!(v["guard"]["enabled"], false);
    assert!(v["elle"].as_str().unwrap().starts_with("not run"));
    let rows = v["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for r in rows {
        let runs = r["anomaly_runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        for run in runs {
            assert_eq!(run["status"], "ok", "{run}");
            assert_eq!(run["guard"]["mode"], "disabled");
            for k in [
                "load1_start",
                "load1_end",
                "cpus",
                "mem_total_bytes",
                "mem_available_bytes",
            ] {
                assert!(run["host"][k].is_number(), "{k}: {run}");
            }
            assert_eq!(run["inconsistent_models"], 0);
        }
        assert_eq!(r["total_seconds"]["n"], 2);
        assert!(r["peak_bytes"]["median"].as_f64().unwrap() > 0.0);
        let order: Vec<&str> = r["stage_order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect();
        for s in ["parse", "item-edges", "predicate-edges", "scc"] {
            assert!(order.contains(&s), "{order:?}");
            assert!(r["stages"][s]["median"].is_number());
        }
        assert!(r["file_bytes"].as_u64().unwrap() > 0);
        assert!(r["generate_seconds"].is_number());
    }
    let d = &rows[1];
    assert_eq!(d["family"], "d");
    assert_eq!(d["elle_runs"].as_array().unwrap().len(), 0);
    assert!(d["elle_seconds"].is_null());
    let adya = d["adya_runs"].as_array().unwrap();
    if d.get("adya_note").is_none() {
        assert_eq!(adya.len(), 2);
        assert!(
            adya.iter()
                .all(|a| a["status"] == "ok" && a["verdict"] == "valid"),
            "{adya:?}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}
