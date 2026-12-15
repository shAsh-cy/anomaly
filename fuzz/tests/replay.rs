//! Replay `check_structured` inputs outside libFuzzer.
//!
//! One input: print the decoded history as JSONL and the comparison.
//! `ANOMALY_FUZZ_INPUT=path cargo +nightly test --release --test replay -- --ignored --nocapture replay`
//!
//! A corpus directory: tally what the comparisons did.
//! `ANOMALY_FUZZ_CORPUS=dir cargo +nightly test --release --test replay -- --ignored --nocapture tally`
#![forbid(unsafe_code)]

use anomaly_core::check::{CheckOptions, check};
use anomaly_fuzz::{generate, oracle};
use anomaly_history::OpType;
use anomaly_history::io::{History, Limits, read_history, write_history};
use arbitrary::Unstructured;
use std::time::Instant;

fn decode(data: &[u8]) -> Option<anomaly_history::io::History> {
    generate::history(&mut Unstructured::new(data)).ok()
}

#[test]
#[ignore = "needs ANOMALY_FUZZ_INPUT"]
fn replay() {
    let path = std::env::var("ANOMALY_FUZZ_INPUT").expect("set ANOMALY_FUZZ_INPUT");
    let h = decode(&std::fs::read(path).expect("read input")).expect("decode");
    println!("{}", anomaly_history::io::write_history(&h));
    let t = Instant::now();
    let c = oracle::compare(&h);
    println!("{c:?} in {:?}", t.elapsed());
    // Per model, with the largest share `compare` can give one model.
    let limits = anomaly_oracle_brute::OracleLimits {
        max_completions: oracle::TOTAL_COMPLETIONS,
        max_txns: oracle::MAX_TXNS,
    };
    for m in anomaly_oracle_brute::Model::ALL {
        let t = Instant::now();
        let v = anomaly_oracle_brute::decide_model(&h, m, &limits);
        println!("  {}: oracle {v:?} in {:?}", m.name(), t.elapsed());
    }
    assert_eq!(c.violation, None);
}

#[test]
#[ignore = "needs ANOMALY_FUZZ_CORPUS"]
fn tally() {
    let dir = std::env::var("ANOMALY_FUZZ_CORPUS").expect("set ANOMALY_FUZZ_CORPUS");
    let (mut inputs, mut total) = (0u64, oracle::Comparison::default());
    let mut violations = Vec::new();
    let t = Instant::now();
    let mut slowest = (std::time::Duration::ZERO, std::path::PathBuf::new());
    for entry in std::fs::read_dir(dir).expect("read corpus") {
        let path = entry.expect("entry").path();
        let Some(h) = decode(&std::fs::read(&path).expect("read input")) else {
            continue;
        };
        inputs += 1;
        let t0 = Instant::now();
        let c = oracle::compare(&h);
        total.checker_inconsistent += c.checker_inconsistent;
        total.oracle_inconsistent += c.oracle_inconsistent;
        total.too_large += c.too_large;
        total.limitation += c.limitation;
        total.not_sized += c.not_sized;
        let took = t0.elapsed();
        if took > slowest.0 {
            slowest = (took, path.clone());
        }
        if c.limitation > 0 {
            // What the oracle would have said on the skipped verdict.
            let lim = anomaly_oracle_brute::OracleLimits {
                max_completions: oracle::TOTAL_COMPLETIONS,
                max_txns: oracle::MAX_TXNS,
            };
            let v = anomaly_oracle_brute::decide_model(
                &h,
                anomaly_oracle_brute::Model::ReadUncommitted,
                &lim,
            );
            println!("limitation skip {}: oracle would say {v:?}", path.display());
        }
        if let Some(m) = c.violation {
            violations.push((path, m));
        }
    }
    println!(
        "inputs {inputs} in {:?}: checker inconsistent {}, oracle inconsistent {}, \
         too large {}, limitation skipped {}, not sized {}, violations {}; \
         slowest {:?} ({})",
        t.elapsed(),
        total.checker_inconsistent,
        total.oracle_inconsistent,
        total.too_large,
        total.limitation,
        total.not_sized,
        violations.len(),
        slowest.0,
        slowest.1.display()
    );
    assert!(violations.is_empty(), "{violations:?}");
}

/// Transactions as (invoke position, completion position).
fn txns(h: &History) -> Vec<(usize, Option<usize>)> {
    let mut open: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
    let mut out = Vec::new();
    for (i, op) in h.ops.iter().enumerate() {
        if op.kind == OpType::Invoke {
            if let Some(prev) = open.insert(op.process, i) {
                out.push((prev, None));
            }
        } else if let Some(inv) = open.remove(&op.process) {
            out.push((inv, Some(i)));
        }
    }
    out.extend(open.into_values().map(|i| (i, None)));
    out
}

fn reindex(mut h: History) -> History {
    for (i, op) in (0u64..).zip(h.ops.iter_mut()) {
        op.index = i;
    }
    h
}

/// Smaller histories: one transaction removed, or one micro-operation
/// removed from a transaction's invoke and completion.
fn shrinks(h: &History) -> Vec<History> {
    let mut out = Vec::new();
    let ts = txns(h);
    for &(inv, done) in &ts {
        let mut g = h.clone();
        let mut drop = vec![inv];
        drop.extend(done);
        drop.sort_unstable();
        for i in drop.into_iter().rev() {
            g.ops.remove(i);
        }
        out.push(reindex(g));
    }
    for &(inv, done) in &ts {
        for j in 0..h.ops[inv].txn.len() {
            if h.ops[inv].txn.len() == 1 {
                continue;
            }
            let mut g = h.clone();
            g.ops[inv].txn.remove(j);
            if let Some(d) = done {
                g.ops[d].txn.remove(j);
            }
            out.push(g);
        }
    }
    out
}

/// Replay a JSONL history and, if it violates soundness, shrink it to a
/// local minimum and print it with the checker's anomalies.
/// `ANOMALY_FUZZ_JSONL=path cargo +nightly test --release --test replay -- --ignored --nocapture minimise`
#[test]
#[ignore = "needs ANOMALY_FUZZ_JSONL"]
fn minimise() {
    let path = std::env::var("ANOMALY_FUZZ_JSONL").expect("set ANOMALY_FUZZ_JSONL");
    let text = std::fs::read_to_string(path).expect("read history");
    let mut h = read_history(&text, &Limits::default()).expect("parse");
    let Some(model) = oracle::compare(&h).violation else {
        println!("no violation");
        return;
    };
    'outer: loop {
        for g in shrinks(&h) {
            if oracle::compare(&g).violation.as_deref() == Some(model.as_str()) {
                h = g;
                continue 'outer;
            }
        }
        break;
    }
    println!("violation under {model}, minimised:\n{}", write_history(&h));
    let opts = CheckOptions {
        models: vec![model.clone()],
        budget_ms: None,
        step_budget: Some(oracle::STEP_BUDGET),
        clock: None,
    };
    let report = check(&h, &opts);
    for a in &report.anomalies {
        println!("{}", serde_json::to_string(a).unwrap_or_default());
    }
}
