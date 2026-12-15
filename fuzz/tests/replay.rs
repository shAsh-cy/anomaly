//! Replay `check_structured` inputs outside libFuzzer.
//!
//! One input: print the decoded history as JSONL and the comparison.
//! `ANOMALY_FUZZ_INPUT=path cargo +nightly test --release --test replay -- --ignored --nocapture replay`
//!
//! A corpus directory: tally what the comparisons did.
//! `ANOMALY_FUZZ_CORPUS=dir cargo +nightly test --release --test replay -- --ignored --nocapture tally`
#![forbid(unsafe_code)]

use anomaly_fuzz::{generate, oracle};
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
    assert_eq!(c.violation, None);
}

#[test]
#[ignore = "needs ANOMALY_FUZZ_CORPUS"]
fn tally() {
    let dir = std::env::var("ANOMALY_FUZZ_CORPUS").expect("set ANOMALY_FUZZ_CORPUS");
    let (mut inputs, mut total) = (0u64, oracle::Comparison::default());
    let mut violations = Vec::new();
    let t = Instant::now();
    for entry in std::fs::read_dir(dir).expect("read corpus") {
        let path = entry.expect("entry").path();
        let Some(h) = decode(&std::fs::read(&path).expect("read input")) else {
            continue;
        };
        inputs += 1;
        let c = oracle::compare(&h);
        total.checker_inconsistent += c.checker_inconsistent;
        total.oracle_inconsistent += c.oracle_inconsistent;
        total.too_large += c.too_large;
        total.limitation += c.limitation;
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
         too large {}, limitation skipped {}, violations {}",
        t.elapsed(),
        total.checker_inconsistent,
        total.oracle_inconsistent,
        total.too_large,
        total.limitation,
        violations.len()
    );
    assert!(violations.is_empty(), "{violations:?}");
}
