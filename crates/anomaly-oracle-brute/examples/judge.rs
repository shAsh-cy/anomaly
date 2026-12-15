//! Judge single histories: for each file, print per model the checker's
//! verdict, the brute-force oracle's verdict, and whether the pair is a
//! soundness violation (checker inconsistent, oracle consistent).
//!
//! ```text
//! cargo run --release -p anomaly-oracle-brute --example judge -- FILE.jsonl...
//! ```
//!
//! Exit status 1 if any file has a violation, 2 on a read or parse error.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::io::{Limits, read_history};
use anomaly_oracle_brute::{Model, OracleLimits, OracleVerdict, decide_model};

fn main() {
    let mut violation = false;
    for path in std::env::args().skip(1) {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{path}: {e}");
                std::process::exit(2);
            }
        };
        let h = match read_history(&text, &Limits::default()) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("{path}: {e}");
                std::process::exit(2);
            }
        };
        let report = check(&h, &CheckOptions::default());
        println!("{path}");
        for m in Model::ALL {
            let checker =
                report
                    .models
                    .iter()
                    .find(|v| v.model == m.name())
                    .map_or("missing", |v| {
                        if v.verdict == Verdict::Inconsistent {
                            "inconsistent"
                        } else {
                            "consistent"
                        }
                    });
            let oracle = match decide_model(&h, m, &OracleLimits::default()) {
                OracleVerdict::Consistent => "consistent",
                OracleVerdict::Inconsistent => "inconsistent",
                OracleVerdict::TooLarge => "too-large",
                OracleVerdict::UnknownModel => "unknown-model",
            };
            let bad = checker == "inconsistent" && oracle == "consistent";
            violation |= bad;
            let flag = if bad { "  VIOLATION" } else { "" };
            println!(
                "  {:<36} checker {checker:<13} oracle {oracle}{flag}",
                m.name()
            );
        }
        let classes: Vec<String> = report.anomalies.iter().map(|a| a.name.clone()).collect();
        println!("  classes: {}", classes.join(", "));
    }
    std::process::exit(i32::from(violation));
}
