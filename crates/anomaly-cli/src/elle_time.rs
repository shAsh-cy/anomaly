//! `anomaly elle-time`: time one Elle check of a history's item projection
//! (wall time and status, timeouts and out-of-memory included), for
//! benchmark scripts. In Rust, call [`crate::elle_jvm::Elle::time_one`].

use crate::oracles::Elle;
use anyhow::{Result, bail};
use serde_json::json;
use std::path::Path;

/// Print one JSON line: model, cold, wall seconds, Elle's own time, status,
/// and the limits used.
pub fn run(file: &Path, model: &str, cold: bool) -> Result<i32> {
    let h = crate::convert_cmd::load_unbounded(file)?;
    let scratch = std::env::temp_dir().join(format!("anomaly-elle-time-{}", std::process::id()));
    let Some(elle) = Elle::find(&scratch) else {
        bail!("elle-cli is not installed (ANOMALY_ELLE_JAR; tools/oracles/install-elle.sh)");
    };
    let t = elle.time_one(&h, model, cold);
    println!(
        "{}",
        json!({"model": model, "cold": cold, "ops": h.ops.len(),
               "wall_s": t.wall.as_secs_f64(), "elle_ms": t.elle_ms,
               "status": t.status.label(), "elle": elle.version(),
               "config": elle.config().to_json()})
    );
    drop(elle);
    let _ = std::fs::remove_dir_all(scratch);
    Ok(0)
}
