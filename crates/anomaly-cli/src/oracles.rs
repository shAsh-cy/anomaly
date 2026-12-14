//! External checkers on the item projection: adya (installed) and Elle
//! (only when `ANOMALY_ELLE_JAR` names an elle-cli jar). Both read the
//! Elle list-append EDN written by `anomaly convert --to elle`.

use crate::convert_cmd::item_edn;
use anomaly_history::io::History;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Outcome of one external check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtStatus {
    /// Consistent with the model.
    Valid,
    /// Anomalies violating the model.
    Invalid,
    /// The checker could not decide.
    Unknown,
    /// The checker is not installed or the history cannot be projected.
    NotRun,
    /// The checker failed.
    Error,
}

impl ExtStatus {
    /// Label used in evidence files.
    pub fn label(self) -> &'static str {
        match self {
            ExtStatus::Valid => "valid",
            ExtStatus::Invalid => "invalid",
            ExtStatus::Unknown => "unknown",
            ExtStatus::NotRun => "not-run",
            ExtStatus::Error => "error",
        }
    }
}

/// One verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtVerdict {
    /// Status.
    pub status: ExtStatus,
    /// Anomaly names reported, sorted.
    pub anomalies: Vec<String>,
    /// Why it was not run or failed.
    pub note: String,
    /// Wall time of the external process.
    pub seconds: f64,
}

impl ExtVerdict {
    /// A verdict for a checker that did not run.
    pub fn not_run(note: &str) -> ExtVerdict {
        ExtVerdict {
            status: ExtStatus::NotRun,
            anomalies: Vec::new(),
            note: note.to_string(),
            seconds: 0.0,
        }
    }

    /// Deterministic JSON (no time).
    pub fn to_json(&self) -> Value {
        json!({"status": self.status.label(), "anomalies": self.anomalies, "note": self.note})
    }
}

static SCRATCH: AtomicU64 = AtomicU64::new(0);

fn scratch_file(dir: &Path, ext: &str) -> PathBuf {
    let n = SCRATCH.fetch_add(1, Ordering::SeqCst);
    dir.join(format!("x-{}-{n}.{ext}", std::process::id()))
}

/// The adya binary.
#[derive(Debug, Clone)]
pub struct Adya {
    bin: PathBuf,
    scratch: PathBuf,
}

/// Locate a program: an environment variable, then `~/.cargo/bin`, then `PATH`.
fn locate(var: &str, name: &str) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(var) {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(p) = home.map(|h| h.join(".cargo/bin").join(name))
        && p.exists()
    {
        return Some(p);
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(name))
            .find(|p| p.exists())
    })
}

impl Adya {
    /// adya from `ANOMALY_ADYA_BIN`, `~/.cargo/bin` or `PATH`; scratch files
    /// go to `scratch`.
    pub fn find(scratch: &Path) -> Option<Adya> {
        let bin = locate("ANOMALY_ADYA_BIN", "adya")?;
        std::fs::create_dir_all(scratch).ok()?;
        Some(Adya {
            bin,
            scratch: scratch.to_path_buf(),
        })
    }

    /// `adya --version`.
    pub fn version(&self) -> String {
        Command::new(&self.bin)
            .arg("--version")
            .output()
            .map_or_else(
                |_| String::new(),
                |o| String::from_utf8_lossy(&o.stdout).trim().to_string(),
            )
    }

    /// Check the item projection of `h` against `model`.
    pub fn check(&self, h: &History, model: &str) -> ExtVerdict {
        match item_edn(h) {
            Ok(edn) => self.check_edn(&edn, model),
            Err(e) => ExtVerdict::not_run(&format!("no item projection: {e:#}")),
        }
    }

    /// Check EDN text against `model`.
    pub fn check_edn(&self, edn: &str, model: &str) -> ExtVerdict {
        let file = scratch_file(&self.scratch, "edn");
        if let Err(e) = std::fs::write(&file, edn) {
            return error(&format!("writing {}: {e}", file.display()), 0.0);
        }
        let t0 = Instant::now();
        let out = Command::new(&self.bin)
            .args(["check", "--model", "list-append", "-c", model, "--json"])
            .arg(&file)
            .output();
        let secs = t0.elapsed().as_secs_f64();
        let _ = std::fs::remove_file(&file);
        match out {
            Ok(o) => parse_adya(o.status.code(), &o.stdout, &o.stderr, secs),
            Err(e) => error(&format!("running adya: {e}"), secs),
        }
    }
}

fn error(note: &str, seconds: f64) -> ExtVerdict {
    ExtVerdict {
        status: ExtStatus::Error,
        anomalies: Vec::new(),
        note: note.to_string(),
        seconds,
    }
}

/// Parse adya's exit status and `--json` report.
pub fn parse_adya(code: Option<i32>, stdout: &[u8], stderr: &[u8], seconds: f64) -> ExtVerdict {
    let status = match code {
        Some(0) => ExtStatus::Valid,
        Some(1) => ExtStatus::Invalid,
        Some(2) => ExtStatus::Unknown,
        _ => {
            let msg = String::from_utf8_lossy(stderr);
            return error(msg.lines().next().unwrap_or("adya failed"), seconds);
        }
    };
    let v: Value = serde_json::from_slice(stdout).unwrap_or(Value::Null);
    let mut anomalies: Vec<String> = v["anomaly_types"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a.as_str().map(String::from))
        .collect();
    anomalies.sort();
    anomalies.dedup();
    ExtVerdict {
        status,
        anomalies,
        note: String::new(),
        seconds,
    }
}

/// elle-cli, when `ANOMALY_ELLE_JAR` names its standalone jar.
#[derive(Debug, Clone)]
pub struct Elle {
    jar: PathBuf,
    java: PathBuf,
    scratch: PathBuf,
}

/// Note used wherever Elle did not run.
pub const ELLE_ABSENT: &str = "elle-cli not installed (ANOMALY_ELLE_JAR unset)";

impl Elle {
    /// elle-cli from `ANOMALY_ELLE_JAR`, run with `java` from `JAVA_HOME`
    /// or `PATH`.
    pub fn find(scratch: &Path) -> Option<Elle> {
        let jar = PathBuf::from(std::env::var_os("ANOMALY_ELLE_JAR")?);
        if !jar.exists() {
            return None;
        }
        let java = std::env::var_os("JAVA_HOME")
            .map(|h| PathBuf::from(h).join("bin/java"))
            .filter(|p| p.exists())
            .or_else(|| locate("ANOMALY_JAVA", "java"))?;
        std::fs::create_dir_all(scratch).ok()?;
        Some(Elle {
            jar,
            java,
            scratch: scratch.to_path_buf(),
        })
    }

    /// Check the item projection of `h` against `model`. elle-cli prints
    /// `<file>\t<valid?>`; with `--verbose` it adds the anomaly map.
    pub fn check(&self, h: &History, model: &str) -> ExtVerdict {
        let edn = match item_edn(h) {
            Ok(e) => e,
            Err(e) => return ExtVerdict::not_run(&format!("no item projection: {e:#}")),
        };
        let file = scratch_file(&self.scratch, "edn");
        if let Err(e) = std::fs::write(&file, edn) {
            return error(&format!("writing {}: {e}", file.display()), 0.0);
        }
        let t0 = Instant::now();
        let out = Command::new(&self.java)
            .arg("-jar")
            .arg(&self.jar)
            .args(["--model", "list-append", "--consistency-models", model])
            .arg(&file)
            .output();
        let secs = t0.elapsed().as_secs_f64();
        let _ = std::fs::remove_file(&file);
        match out {
            Ok(o) => parse_elle(&String::from_utf8_lossy(&o.stdout), secs),
            Err(e) => error(&format!("running elle-cli: {e}"), secs),
        }
    }
}

/// Parse elle-cli's `<file>\t<true|false|:unknown>` line.
pub fn parse_elle(stdout: &str, seconds: f64) -> ExtVerdict {
    let word = stdout
        .lines()
        .find_map(|l| l.split('\t').nth(1))
        .unwrap_or("")
        .trim();
    let status = match word {
        "true" => ExtStatus::Valid,
        "false" => ExtStatus::Invalid,
        ":unknown" | "unknown" => ExtStatus::Unknown,
        _ => return error("unrecognised elle-cli output", seconds),
    };
    ExtVerdict {
        status,
        anomalies: Vec::new(),
        note: String::new(),
        seconds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_outputs() {
        let v = parse_adya(
            Some(1),
            br#"{"anomaly_types":["G2-item","G0","G0"]}"#,
            b"",
            0.5,
        );
        assert_eq!(v.status, ExtStatus::Invalid);
        assert_eq!(v.anomalies, vec!["G0", "G2-item"]);
        assert_eq!(
            parse_adya(Some(0), b"{}", b"", 0.0).status,
            ExtStatus::Valid
        );
        assert_eq!(
            parse_adya(Some(2), b"", b"", 0.0).status,
            ExtStatus::Unknown
        );
        let e = parse_adya(Some(3), b"", b"bad model\nmore", 0.0);
        assert_eq!((e.status, e.note.as_str()), (ExtStatus::Error, "bad model"));
        assert_eq!(parse_elle("h.edn\ttrue\n", 0.0).status, ExtStatus::Valid);
        assert_eq!(parse_elle("h.edn\tfalse\n", 0.0).status, ExtStatus::Invalid);
        assert_eq!(parse_elle("h\t:unknown", 0.0).status, ExtStatus::Unknown);
        assert_eq!(parse_elle("", 0.0).status, ExtStatus::Error);
        let n = ExtVerdict::not_run("x");
        assert_eq!(n.to_json()["status"], "not-run");
        for s in [ExtStatus::Valid, ExtStatus::Unknown, ExtStatus::Error] {
            assert_ne!(s.label(), "");
        }
    }

    #[test]
    fn missing_elle_and_scratch_names() {
        let d = std::env::temp_dir();
        assert_ne!(scratch_file(&d, "edn"), scratch_file(&d, "edn"));
        if std::env::var_os("ANOMALY_ELLE_JAR").is_none() {
            assert!(Elle::find(&d).is_none());
        }
    }
}
