//! Count the syntactic exhaustive set, or run the soundness gate on it.
//!
//! ```text
//! cargo run --release -p anomaly-oracle-brute --example syntax -- syn2x2 count
//! cargo run --release -p anomaly-oracle-brute --example syntax -- syn2x2 gate 2
//! ```
//!
//! `count` prints canonical skeletons and histories; `gate THREADS` runs
//! the checker and, where it rules a model out, the oracle, and prints
//! per model the counts and the violations.

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::io::History;
use anomaly_oracle_brute::syntax::{SyntaxBounds, count, syntax_gate};
use anomaly_oracle_brute::{Model, OracleLimits};
use std::time::Instant;

fn checker(h: &History) -> Vec<(String, bool)> {
    check(h, &CheckOptions::default())
        .models
        .into_iter()
        .map(|m| (m.model, m.verdict == Verdict::Inconsistent))
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = args.first().map_or("syn2x2", String::as_str);
    let Some(b) = SyntaxBounds::preset(name) else {
        eprintln!("unknown bounds {name}");
        std::process::exit(2);
    };
    let start = Instant::now();
    if args.get(1).is_none_or(|a| a == "count") {
        let (s, h) = count(&b);
        let secs = start.elapsed().as_secs_f64();
        println!("{name}: {s} skeletons, {h} histories ({secs:.1} s)");
        return;
    }
    let threads = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(1);
    let names: Vec<&str> = Model::ALL.iter().map(|m| m.name()).collect();
    let st = syntax_gate(
        &b,
        checker,
        &names,
        &OracleLimits::default(),
        threads,
        false,
    );
    let secs = start.elapsed().as_secs_f64();
    println!(
        "{name}: {} skeletons, {} histories, {secs:.1} s",
        st.skeletons, st.histories
    );
    for m in &st.models {
        println!(
            "{} checker={} oracle={} too_large={} violations={}",
            m.model,
            m.checker_inconsistent,
            m.oracle_inconsistent,
            m.oracle_too_large,
            m.violations
        );
    }
    for v in &st.kept {
        println!("violation under {}:\n{}", v.model, v.jsonl);
    }
}
