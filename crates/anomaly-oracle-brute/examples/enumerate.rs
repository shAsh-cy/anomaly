//! Count enumerated or random histories and time the oracle on them.
//!
//! ```text
//! cargo run --release -p anomaly-oracle-brute --example enumerate -- tiny
//! cargo run --release -p anomaly-oracle-brute --example enumerate -- small
//! cargo run --release -p anomaly-oracle-brute --example enumerate -- deletes
//! cargo run --release -p anomaly-oracle-brute --example enumerate -- wide
//! cargo run --release -p anomaly-oracle-brute --example enumerate -- random 10000
//! cargo run --release -p anomaly-oracle-brute --example enumerate -- tiny count
//! ```
//!
//! Prints the number of histories, and per model how many the oracle found
//! consistent, inconsistent or too large, with the wall time.

use anomaly_history::io::History;
use anomaly_oracle_brute::{
    Bounds, Enumerator, Model, OracleLimits, OracleVerdict, RandomParams, decide_model,
    random_history,
};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let which = args.first().map_or("tiny", String::as_str);
    let count_only = args.get(1).is_some_and(|a| a == "count");
    let histories: Box<dyn Iterator<Item = History>> = match which {
        "random" => {
            let n: u64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1000);
            let p = RandomParams::default();
            Box::new((0..n).map(move |seed| random_history(seed, &p)))
        }
        other => {
            let Some(b) = Bounds::preset(other) else {
                eprintln!("unknown set {other}; use tiny, small, deletes, wide or random N");
                std::process::exit(2);
            };
            Box::new(Enumerator::new(b))
        }
    };
    let limits = OracleLimits::default();
    let start = Instant::now();
    let mut n = 0u64;
    // Per model: consistent, inconsistent, too large.
    let mut counts = [[0u64; 3]; 8];
    for h in histories {
        n += 1;
        if count_only {
            continue;
        }
        for (i, m) in Model::ALL.into_iter().enumerate() {
            let k = match decide_model(&h, m, &limits) {
                OracleVerdict::Consistent => 0,
                OracleVerdict::Inconsistent => 1,
                OracleVerdict::TooLarge | OracleVerdict::UnknownModel => 2,
            };
            counts[i][k] += 1;
        }
    }
    let secs = start.elapsed().as_secs_f64();
    println!("set {which}: {n} histories in {secs:.2} s");
    if count_only {
        return;
    }
    println!("model consistent inconsistent too-large");
    for (i, m) in Model::ALL.into_iter().enumerate() {
        let [c, x, t] = counts[i];
        println!("{} {c} {x} {t}", m.name());
    }
}
