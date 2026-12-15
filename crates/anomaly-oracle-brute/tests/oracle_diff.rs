//! Oracle differential, as a seeded property test: bytes choose a small
//! history of the syntactic space (`syntax::from_bytes`), the checker runs
//! at every model, and every model it rules out goes to the brute-force
//! oracle, which must not find a consistent completion (R2). The fuzz
//! target `oracle_diff` runs the same property on libFuzzer's inputs.
//!
//! `oracle_diff_small` (300 cases) runs with the unit tests;
//! `oracle_diff_gate` (100,000 cases by default, `ANOMALY_ORACLE_DIFF_CASES`)
//! runs in the bounded gate stage in a release build.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::io::{History, write_history};
use anomaly_oracle_brute::syntax::from_bytes;
use anomaly_oracle_brute::{Model, OracleLimits, OracleVerdict, decide_model};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

/// Oracle work per model: the inputs are small, so a decision rarely
/// needs more; a `TooLarge` answer decides nothing.
const LIMITS: OracleLimits = OracleLimits {
    max_completions: 200_000,
    max_txns: 12,
};

/// The first model the checker rules out and the oracle accepts.
fn violation(h: &History) -> Option<String> {
    let opts = CheckOptions {
        step_budget: Some(20_000),
        clock: None,
        ..CheckOptions::default()
    };
    let rep = check(h, &opts);
    for mv in rep.models {
        if mv.verdict != Verdict::Inconsistent {
            continue;
        }
        let m = Model::parse(&mv.model)?;
        if decide_model(h, m, &LIMITS) == OracleVerdict::Consistent {
            return Some(mv.model);
        }
    }
    None
}

fn run(cases: u32) {
    let config = Config {
        cases,
        failure_persistence: None,
        ..Config::default()
    };
    // A fixed seed: the same inputs on every run.
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]);
    let mut runner = TestRunner::new_with_rng(config, rng);
    let result = runner.run(&prop::collection::vec(any::<u8>(), 0..160), |data| {
        let h = from_bytes(&data);
        if let Some(m) = violation(&h) {
            return Err(TestCaseError::fail(format!(
                "checker rules out {m}, oracle finds a consistent completion:\n{}",
                write_history(&h)
            )));
        }
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
}

#[test]
fn oracle_diff_small() {
    run(300);
}

#[test]
#[ignore = "100,000 cases; run with --ignored --release (scripts/gate/enumerate.sh bounded)"]
fn oracle_diff_gate() {
    let cases = std::env::var("ANOMALY_ORACLE_DIFF_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let t = std::time::Instant::now();
    run(cases);
    eprintln!(
        "oracle_diff: {cases} cases, {:.1} s",
        t.elapsed().as_secs_f64()
    );
}
