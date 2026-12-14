//! The `anomaly` binary.
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    println!("anomaly {}", env!("CARGO_PKG_VERSION"));
    ExitCode::SUCCESS
}
