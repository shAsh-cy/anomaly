//! The work budget bounds the oracle's run time (fuzz regression).

use anomaly_history::io::{Limits, read_history};
use anomaly_oracle_brute::{Model, OracleLimits, OracleVerdict, decide_model};
use std::time::{Duration, Instant};

/// Found by fuzzing: with the old budget, which counted only valid
/// chains, this history ran 266 s at read-uncommitted with a bound of
/// 4,000. Every unit of search work now counts.
const SLOW: &str = include_str!("data/oracle-slow-read-uncommitted.jsonl");

#[test]
fn budget_bounds_the_run_time_of_the_fuzz_regression() {
    let h = read_history(SLOW, &Limits::default()).expect("history parses");
    let limits = OracleLimits {
        max_completions: 4_000,
        ..OracleLimits::default()
    };
    for m in Model::ALL {
        let start = Instant::now();
        let v = decide_model(&h, m, &limits);
        let took = start.elapsed();
        assert!(
            took < Duration::from_secs(5),
            "{} took {took:?} ({v:?})",
            m.name()
        );
        // 4,000 units are too few to finish this history under any model.
        assert_eq!(v, OracleVerdict::TooLarge, "{}", m.name());
    }
}
