//! Inputs found by fuzzing, pinned with their correct verdicts.
#![allow(clippy::unwrap_used)]

mod common;

use anomaly_history::Verdict;
use anomaly_history::io::{Limits, read_history};
use common::*;

fn check_text(text: &str) -> anomaly_history::Report {
    run(&read_history(text, &Limits::default()).unwrap())
}

/// Only read-uncommitted admits these histories: the inserting
/// transaction must have aborted, so the other read is a dirty read.
fn consistent_only_at_ru(rep: &anomaly_history::Report) {
    assert!(
        !names(rep).iter().any(|n| n == "lifecycle-violation"),
        "{:?}",
        names(rep)
    );
    assert!(names(rep).iter().any(|n| n == "G1a"), "{:?}", names(rep));
    for m in &rep.models {
        let want = if m.model == "read-uncommitted" {
            Verdict::Consistent
        } else {
            Verdict::Inconsistent
        };
        assert_eq!(m.verdict, want, "{}: {:?}", m.model, names(rep));
    }
}

/// T1 (invoke only) upserts row 3 and inserts row 1; T2 upserts row 1,
/// getting [8], and reads row 3 as [2]. Under read-uncommitted: T1's
/// upsert applies, T2 inserts row 1 by its upsert, dirty-reads row 3 and
/// commits, then T1's insert of row 1 fails on the duplicate key and T1
/// aborts. The trace [8] not starting with T1's insert token is no
/// lifecycle violation.
#[test]
fn uncommitted_insert_that_failed_on_an_existing_row() {
    let text = r#"{"v":1,"workload":"c","tables":["t0","t1"],"indexed":[],"target":"fuzz","seed":0}
{"index":0,"process":1,"session":1,"type":"invoke","time":0,"txn":[{"f":"ups","tbl":0,"id":3,"tok":2,"attr":3,"wbit":3,"grp":1,"out":null},{"f":"ins","tbl":0,"id":1,"tok":4,"attr":3,"wbit":1,"grp":1}]}
{"index":1,"process":2,"session":0,"type":"invoke","time":20,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":null},{"f":"r","tbl":0,"id":3,"lock":true,"out":null}]}
{"index":2,"process":2,"session":0,"type":"ok","time":35,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":[8]},{"f":"r","tbl":0,"id":3,"lock":true,"out":[2]}]}
"#;
    consistent_only_at_ru(&check_text(text));
}

/// The same with an `info` outcome (fuzz/regressions/
/// p0-info-insert-lifecycle.jsonl): T0's insert of row 1 failed, so T0
/// aborted and the read of row 4 as [1, 2] is dirty.
#[test]
fn info_insert_that_failed_on_an_existing_row() {
    let text = r#"{"v":1,"workload":"d","tables":["t0","t1"],"indexed":["t0"],"target":"fuzz","seed":0}
{"index":0,"process":0,"session":0,"type":"invoke","time":0,"txn":[{"f":"ins","tbl":0,"id":4,"tok":1,"attr":2,"wbit":4,"grp":0},{"f":"mv","tbl":0,"id":4,"tok":2,"attr":0},{"f":"ins","tbl":0,"id":1,"tok":3,"attr":0,"wbit":1,"grp":1}]}
{"index":1,"process":0,"session":0,"type":"info","time":35,"txn":[{"f":"ins","tbl":0,"id":4,"tok":1,"attr":2,"wbit":4,"grp":0},{"f":"mv","tbl":0,"id":4,"tok":2,"attr":0},{"f":"ins","tbl":0,"id":1,"tok":3,"attr":0,"wbit":1,"grp":1}]}
{"index":2,"process":1,"session":0,"type":"invoke","time":70,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":0,"wbit":1,"grp":1,"out":null},{"f":"r","tbl":0,"id":1,"out":null}]}
{"index":3,"process":1,"session":0,"type":"ok","time":75,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":0,"wbit":1,"grp":1,"out":null},{"f":"r","tbl":0,"id":1,"out":[8]}]}
{"index":4,"process":1,"session":0,"type":"invoke","time":80,"txn":[{"f":"r","tbl":0,"id":4,"lock":true,"out":null}]}
{"index":5,"process":1,"session":0,"type":"ok","time":85,"txn":[{"f":"r","tbl":0,"id":4,"lock":true,"out":[1,2]}]}
"#;
    consistent_only_at_ru(&check_text(text));
}

/// A committed insert whose token does not start the trace stays a
/// lifecycle violation.
#[test]
fn committed_insert_not_first_is_a_lifecycle_violation() {
    let text = r#"{"v":1,"workload":"c","tables":["t0"],"indexed":[],"target":"fuzz","seed":0}
{"index":0,"process":1,"session":1,"type":"invoke","time":0,"txn":[{"f":"ins","tbl":0,"id":1,"tok":4,"attr":3,"wbit":1,"grp":1}]}
{"index":1,"process":1,"session":1,"type":"ok","time":5,"txn":[{"f":"ins","tbl":0,"id":1,"tok":4,"attr":3,"wbit":1,"grp":1}]}
{"index":2,"process":2,"session":0,"type":"invoke","time":20,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":null}]}
{"index":3,"process":2,"session":0,"type":"ok","time":35,"txn":[{"f":"ups","tbl":0,"id":1,"tok":8,"attr":3,"wbit":1,"grp":1,"out":[8]}]}
"#;
    let rep = check_text(text);
    assert!(
        names(&rep).iter().any(|n| n == "lifecycle-violation"),
        "{:?}",
        names(&rep)
    );
    assert_eq!(verdict(&rep, "read-uncommitted"), Verdict::Inconsistent);
}
