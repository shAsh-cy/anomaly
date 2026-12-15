//! `anomaly scenarios`: curated explorer scenarios from real histories.
//!
//! Reference-engine scenarios search seeds and small budgets for the
//! smallest history whose report holds an anomaly of the wanted class.
//! PostgreSQL scenarios come from a C2 evidence history. Reports are
//! computed without a clock, so the files are deterministic.

use crate::plant::config::{Config, WorkloadKey, run};
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Report;
use anomaly_history::io::{History, write_history};
use anomaly_history::project::item_projection;
use anomaly_refdb::{Level, Mutation};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// A reference-engine scenario.
struct Spec {
    id: &'static str,
    title: &'static str,
    summary: &'static str,
    description: &'static str,
    level: Level,
    workload: &'static str,
    mutation: Option<Mutation>,
    wants: fn(&str) -> bool,
}

const BUDGETS: [u64; 9] = [6, 8, 12, 16, 24, 32, 48, 64, 96];
const SEEDS: u64 = 200;

fn specs() -> Vec<Spec> {
    vec![
        Spec {
            id: "lost-update",
            title: "Lost update",
            summary: "Snapshot isolation without first-committer-wins loses a write.",
            description: "The reference engine at snapshot isolation with planted bug B1: a write that finds a newer committed version is applied anyway. The cycle has one anti-dependency closed by write and read dependencies.",
            level: Level::SnapshotIsolation,
            workload: "d",
            mutation: Some(Mutation::B1LostUpdate),
            wants: |n| n == "G-single",
        },
        Spec {
            id: "aborted-read",
            title: "Aborted read",
            summary: "A committed transaction reads a write of an aborted one.",
            description: "The reference engine at read committed with planted bug B6: an aborted transaction's versions stay visible. A committed reader observes one of them.",
            level: Level::ReadCommitted,
            workload: "d",
            mutation: Some(Mutation::B6AbortLeak),
            wants: |n| n == "G1a",
        },
        Spec {
            id: "long-fork",
            title: "Long fork from replicas",
            summary: "Two replica readers see two independent commits in opposite orders.",
            description: "The reference engine at snapshot isolation with planted bug B7: replicas apply independent commits in different orders. Two read-only transactions on different replicas disagree about which writer came first.",
            level: Level::SnapshotIsolation,
            workload: "e-d",
            mutation: Some(Mutation::B7ReplicaLongFork),
            wants: |n| n.starts_with("G-nonadjacent"),
        },
        Spec {
            id: "stale-session-read",
            title: "Stale read in a session",
            summary: "A session reads from a replica that has not applied its own earlier commit.",
            description: "The unmodified reference engine at snapshot isolation, family E: transactions of one session hop between the primary and asynchronous replicas. Snapshot isolation allows it; strong session snapshot isolation does not.",
            level: Level::SnapshotIsolation,
            workload: "e-a",
            mutation: None,
            wants: |n| n.ends_with("-session") || n.ends_with("-process"),
        },
        Spec {
            id: "g2-item-write-skew",
            title: "Write skew through item reads",
            summary: "G2-item: every anti-dependency of the cycle is an item anti-dependency.",
            description: "The reference engine at serializable snapshot isolation with planted bug B5: item reads leave no read markers, so write skew through item reads commits. Item-level checkers can see this cycle.",
            level: Level::SerializableSnapshotIsolation,
            workload: "a",
            mutation: Some(Mutation::B5SsiBlindSpot),
            wants: |n| n == "G2-item",
        },
        Spec {
            id: "predicate-write-skew-engine",
            title: "Write skew through a predicate",
            summary: "G2: the cycle needs a predicate anti-dependency.",
            description: "The reference engine at serializable snapshot isolation with planted bug P1: range scans take no predicate locks. The cycle closes only through a predicate anti-dependency, which the item projection of the history does not contain.",
            level: Level::SerializableSnapshotIsolation,
            workload: "a",
            mutation: Some(Mutation::P1MissingRangeLock),
            wants: |n| n == "G2",
        },
    ]
}

fn report_of(h: &History) -> Report {
    check(
        h,
        &CheckOptions {
            clock: None,
            ..CheckOptions::default()
        },
    )
}

fn featured(r: &Report, wants: fn(&str) -> bool) -> Option<u32> {
    r.anomalies.iter().find(|a| wants(&a.name)).map(|a| a.id)
}

fn search(s: &Spec) -> Option<(History, Report, u32, u64, u64)> {
    for budget in BUDGETS {
        for seed in 0..SEEDS {
            let cfg = Config {
                level: s.level,
                workload: WorkloadKey(s.workload),
            };
            let h = run(cfg, s.mutation, seed, budget);
            let r = report_of(&h);
            if let Some(id) = featured(&r, s.wants) {
                return Some((h, r, id, seed, budget));
            }
        }
    }
    None
}

struct Made {
    id: String,
    title: String,
    summary: String,
    value: Value,
}

fn scenario(
    id: &str,
    title: &str,
    description: &str,
    h: &History,
    r: &Report,
    a: Option<u32>,
    by: &str,
) -> Value {
    json!({"v": 1, "generated_by": by, "generated_at": crate::scenarios::stamp(),
           "id": id, "title": title, "description": description,
           "history": write_history(h), "report": r, "anomaly": a})
}

/// Fixed timestamp source: `SOURCE_DATE_EPOCH` if set, else now (UTC).
pub fn stamp() -> String {
    let secs = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        });
    rfc3339(secs)
}

/// Seconds since the epoch as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn rfc3339(secs: u64) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn pg_scenarios(file: &Path, by: &str) -> Result<Vec<Made>> {
    let h = crate::convert_cmd::load(file)?;
    let r = report_of(&h);
    let Some(id) = featured(&r, |n| n == "G2") else {
        bail!("{} holds no predicate G2 anomaly", file.display());
    };
    let p = item_projection(&h).context("item projection")?;
    let pr = report_of(&p);
    let src = file.display();
    Ok(vec![
        Made {
            id: "pg-rr-phantom-write-skew".into(),
            title: "Phantom write skew on PostgreSQL REPEATABLE READ".into(),
            summary: "Predicate G2 on local PostgreSQL, found from the designed workload alone."
                .into(),
            value: scenario(
                "pg-rr-phantom-write-skew",
                "Phantom write skew on PostgreSQL REPEATABLE READ",
                &format!(
                    "A family {} run against local PostgreSQL at REPEATABLE READ, which PostgreSQL documents as snapshot isolation; write skew through predicates is allowed there. The cycle needs a predicate anti-dependency, inferred without search. Source: {src}.",
                    crate::enumerate_cmd::family_label(h.header.workload)
                ),
                &h,
                &r,
                Some(id),
                by,
            ),
        },
        Made {
            id: "pg-rr-item-projection".into(),
            title: "The same run seen by an item-only checker".into(),
            summary: "The item projection of the phantom run: no predicate edges, no G2 cycle."
                .into(),
            value: scenario(
                "pg-rr-item-projection",
                "The same run seen by an item-only checker",
                &format!(
                    "The item projection of the previous scenario (predicate reads become item reads of the returned rows, aggregates are dropped), checked by Anomaly. This is what Elle and adya are given; the predicate cycle cannot be seen in it. Source: {src}."
                ),
                &p,
                &pr,
                pr.anomalies.first().map(|a| a.id),
                by,
            ),
        },
    ])
}

/// `anomaly scenarios`.
pub fn run_cmd(out: &Path, pg: Option<&PathBuf>, by: &str) -> Result<i32> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let mut made = if let Some(f) = pg {
        pg_scenarios(f, by)?
    } else {
        eprintln!("no --pg history given: PostgreSQL scenarios skipped");
        Vec::new()
    };
    for s in specs() {
        let Some((h, r, id, seed, budget)) = search(&s) else {
            eprintln!("{}: no history found within the search bounds", s.id);
            continue;
        };
        let desc = format!("{} Seed {seed}, {budget} transactions.", s.description);
        made.push(Made {
            id: s.id.into(),
            title: s.title.into(),
            summary: s.summary.into(),
            value: scenario(s.id, s.title, &desc, &h, &r, Some(id), by),
        });
    }
    let mut index = Vec::new();
    for m in &made {
        let file = format!("{}.json", m.id);
        std::fs::write(
            out.join(&file),
            serde_json::to_string_pretty(&m.value)? + "\n",
        )?;
        index.push(json!({"id": m.id, "title": m.title, "summary": m.summary, "file": file}));
        println!(
            "{}: {} bytes of history",
            m.id,
            m.value["history"].as_str().map_or(0, str::len)
        );
    }
    let idx = json!({"v": 1, "generated_by": by, "generated_at": stamp(), "scenarios": index});
    std::fs::write(
        out.join("index.json"),
        serde_json::to_string_pretty(&idx)? + "\n",
    )?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_one_search() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_797_292_800), "2026-12-15T00:00:00Z");
        let s = specs()
            .into_iter()
            .find(|s| s.id == "aborted-read")
            .unwrap();
        let (h, r, id, _, _) = search(&s).unwrap();
        assert!(r.anomalies.iter().any(|a| a.id == id));
        let v = scenario("x", "t", "d", &h, &r, Some(id), "test");
        assert_eq!(v["anomaly"], id);
        let dir = std::env::temp_dir().join(format!("anomaly-scen-{}", std::process::id()));
        assert!(pg_scenarios(&dir.join("missing.jsonl"), "t").is_err());
    }
}
