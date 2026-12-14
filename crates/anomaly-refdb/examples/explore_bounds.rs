//! Measure exhaustive exploration: executions and wall time per level and
//! program at the soundness-gate bound (3 transactions of 3
//! micro-operations, 2 rows per table, `attr` in {0, 1, 2}).
//!
//! `cargo run --release -p anomaly-refdb --example explore_bounds`
//!
//! Wall time is measured here, in the driver, only; the engine itself never
//! reads a clock.

#[path = "../tests/common/programs.rs"]
mod programs;

use anomaly_refdb::{EngineConfig, Level, explore};
use std::time::Instant;

fn main() {
    println!("level\tprogram\texecutions\tseconds");
    for level in Level::ALL {
        let cfg = EngineConfig::new(level, programs::header(), 0);
        for (name, prog) in programs::programs() {
            let start = Instant::now();
            let n = explore(&cfg, &prog, |_, _| {});
            let secs = start.elapsed().as_secs_f64();
            println!("{}\t{name}\t{n}\t{secs:.2}", level.label());
        }
    }
}
