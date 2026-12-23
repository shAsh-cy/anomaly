//! External checkers timed as processes on the item projection of a
//! family D history: adya and Elle (a JVM with a heap limit). Output goes
//! to files, not pipes, so a long report cannot block the child. Each run
//! ends as completed, timed out, out of memory, killed by a signal or
//! failed, and is recorded as such.

use serde_json::{Value, json};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How one external run ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Finished with an accepted exit; `verdict` is what the tool said.
    Done { seconds: f64, verdict: String },
    /// Killed at the timeout.
    Timeout { seconds: f64 },
    /// The tool reported that it ran out of memory.
    OutOfMemory { seconds: f64 },
    /// Ended by a signal (for example the kernel's out-of-memory killer).
    Killed { seconds: f64, signal: i32 },
    /// Could not start, or exited with an unexpected status.
    Failed { seconds: f64, reason: String },
}

impl Outcome {
    /// Whether later, larger runs of this tool are pointless.
    pub fn gives_up(&self) -> bool {
        matches!(
            self,
            Outcome::Timeout { .. } | Outcome::OutOfMemory { .. } | Outcome::Killed { .. }
        )
    }

    /// Short label.
    pub fn label(&self) -> &'static str {
        match self {
            Outcome::Done { .. } => "ok",
            Outcome::Timeout { .. } => "timeout",
            Outcome::OutOfMemory { .. } => "out-of-memory",
            Outcome::Killed { .. } => "killed",
            Outcome::Failed { .. } => "failed",
        }
    }

    /// JSON kept with the run.
    pub fn to_json(&self) -> Value {
        let mut v = json!({"status": self.label()});
        match self {
            Outcome::Done { seconds, verdict } => {
                v["seconds"] = json!(seconds);
                v["verdict"] = json!(verdict);
            }
            Outcome::Timeout { seconds } | Outcome::OutOfMemory { seconds } => {
                v["seconds"] = json!(seconds);
            }
            Outcome::Killed { seconds, signal } => {
                v["seconds"] = json!(seconds);
                v["signal"] = json!(signal);
            }
            Outcome::Failed { seconds, reason } => {
                v["seconds"] = json!(seconds);
                v["reason"] = json!(reason);
            }
        }
        v
    }
}

/// Text that marks an out-of-memory end: the JVM's error, and Rust's
/// allocation failure message.
fn says_oom(text: &str) -> bool {
    text.contains("OutOfMemoryError") || text.contains("memory allocation of")
}

/// Run `cmd` with stdout and stderr in `scratch`, kill it after
/// `timeout`, and classify the end. `judge` maps the exit code and stdout
/// to a verdict, or `None` if the exit is not a completed check.
pub fn run_timed(
    cmd: &mut Command,
    scratch: &Path,
    timeout: Duration,
    judge: &dyn Fn(Option<i32>, &str) -> Option<String>,
) -> Outcome {
    let (out, err) = (scratch.join("tool.out"), scratch.join("tool.err"));
    let files = std::fs::File::create(&out).and_then(|o| Ok((o, std::fs::File::create(&err)?)));
    let t0 = Instant::now();
    let fail = |reason: String| Outcome::Failed {
        seconds: t0.elapsed().as_secs_f64(),
        reason,
    };
    let (o, e) = match files {
        Ok(f) => f,
        Err(e) => return fail(format!("scratch files in {}: {e}", scratch.display())),
    };
    let mut child = match cmd.stdin(Stdio::null()).stdout(o).stderr(e).spawn() {
        Ok(c) => c,
        Err(e) => return fail(format!("could not start: {e}")),
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if t0.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Outcome::Timeout {
                    seconds: t0.elapsed().as_secs_f64(),
                };
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return fail(format!("waiting: {e}")),
        }
    };
    let seconds = t0.elapsed().as_secs_f64();
    let stdout = std::fs::read_to_string(&out).unwrap_or_default();
    let stderr = std::fs::read_to_string(&err).unwrap_or_default();
    let _ = (std::fs::remove_file(&out), std::fs::remove_file(&err));
    if says_oom(&stderr) || says_oom(&stdout) {
        return Outcome::OutOfMemory { seconds };
    }
    if let Some(signal) = status.signal() {
        return Outcome::Killed { seconds, signal };
    }
    if let Some(verdict) = judge(status.code(), &stdout) {
        return Outcome::Done { seconds, verdict };
    }
    let tail: String = stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
    Outcome::Failed {
        seconds,
        reason: format!("exit {:?}: {tail}", status.code()),
    }
}

/// adya: exit 0 valid, 1 invalid, 2 unknown.
pub fn adya_judge(code: Option<i32>, _stdout: &str) -> Option<String> {
    match code? {
        0 => Some("valid".into()),
        1 => Some("invalid".into()),
        2 => Some("unknown".into()),
        _ => None,
    }
}

/// elle-cli prints `<file>\t<true|false|:unknown>`.
pub fn elle_judge(_code: Option<i32>, stdout: &str) -> Option<String> {
    let word = stdout.lines().find_map(|l| l.split('\t').nth(1))?.trim();
    match word {
        "true" => Some("valid".into()),
        "false" => Some("invalid".into()),
        ":unknown" | "unknown" => Some("unknown".into()),
        _ => None,
    }
}

/// The adya binary: `ANOMALY_ADYA_BIN`, else `~/.cargo/bin/adya`.
pub fn adya_bin() -> Option<PathBuf> {
    std::env::var_os("ANOMALY_ADYA_BIN")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo/bin/adya")))
        .filter(|p| p.exists())
}

/// The adya command on `edn`.
pub fn adya_cmd(bin: &Path, edn: &Path) -> Command {
    let mut c = Command::new(bin);
    c.args(["check", "--model", "list-append", "-c", "serializable"])
        .arg(edn);
    c
}

/// elle-cli: the jar from `ANOMALY_ELLE_JAR` and `java` from `JAVA_HOME`
/// (else `PATH`), or why Elle is not run.
pub fn elle_parts() -> Result<(PathBuf, PathBuf), String> {
    let jar = std::env::var_os("ANOMALY_ELLE_JAR")
        .map(PathBuf::from)
        .ok_or_else(|| "not run: ANOMALY_ELLE_JAR is unset".to_string())?;
    if !jar.exists() {
        return Err(format!("not run: {} does not exist", jar.display()));
    }
    let java = std::env::var_os("JAVA_HOME")
        .map(|h| PathBuf::from(h).join("bin/java"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("java"));
    Ok((java, jar))
}

/// The Elle command on `edn`: a heap limit, and exit at the first
/// out-of-memory error instead of running on in a degraded JVM.
pub fn elle_cmd(java: &Path, jar: &Path, heap: &str, edn: &Path) -> Command {
    let mut c = Command::new(java);
    c.arg(format!("-Xmx{heap}"))
        .arg("-XX:+ExitOnOutOfMemoryError")
        .arg("-jar")
        .arg(jar)
        .args([
            "--model",
            "list-append",
            "--consistency-models",
            "serializable",
        ])
        .arg(edn);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    fn scratch() -> PathBuf {
        let d = std::env::temp_dir().join(format!("anomaly-bench-tools-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn classifies_every_end() {
        let d = scratch();
        let t = Duration::from_secs(20);
        let r = run_timed(&mut sh("echo 'f\ttrue'"), &d, t, &elle_judge);
        assert_eq!(r.label(), "ok");
        assert!(!r.gives_up());
        assert_eq!(r.to_json()["verdict"], "valid");
        let r = run_timed(&mut sh("exit 1"), &d, t, &adya_judge);
        assert_eq!(r.to_json()["verdict"], "invalid");
        let r = run_timed(&mut sh("echo boom >&2; exit 7"), &d, t, &adya_judge);
        assert!(matches!(&r, Outcome::Failed { reason, .. } if reason.contains("boom")));
        assert!(!r.gives_up());
        let r = run_timed(
            &mut sh("sleep 5"),
            &d,
            Duration::from_millis(100),
            &adya_judge,
        );
        assert_eq!(r.label(), "timeout");
        assert!(r.gives_up());
        let msg =
            "echo 'Terminating due to java.lang.OutOfMemoryError: Java heap space' >&2; exit 3";
        let r = run_timed(&mut sh(msg), &d, t, &elle_judge);
        assert_eq!(r.label(), "out-of-memory");
        let r = run_timed(&mut sh("kill -9 $$"), &d, t, &adya_judge);
        assert_eq!(
            r,
            Outcome::Killed {
                seconds: r.to_json()["seconds"].as_f64().unwrap(),
                signal: 9
            }
        );
        let r = run_timed(&mut Command::new("/nonexistent/tool"), &d, t, &adya_judge);
        assert!(matches!(&r, Outcome::Failed { reason, .. } if reason.contains("could not start")));
        let r = run_timed(&mut sh("true"), &d.join("missing"), t, &adya_judge);
        assert!(matches!(&r, Outcome::Failed { reason, .. } if reason.contains("scratch")));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn judges_and_commands() {
        assert_eq!(adya_judge(Some(2), ""), Some("unknown".into()));
        assert_eq!(adya_judge(None, ""), None);
        assert_eq!(elle_judge(Some(0), "x\t:unknown\n"), Some("unknown".into()));
        assert_eq!(elle_judge(Some(0), "x\tfalse"), Some("invalid".into()));
        assert_eq!(elle_judge(Some(0), "x\tmaybe"), None);
        assert_eq!(elle_judge(Some(0), "no tab"), None);
        let c = elle_cmd(
            Path::new("java"),
            Path::new("e.jar"),
            "2g",
            Path::new("h.edn"),
        );
        let args: Vec<_> = c
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[0], "-Xmx2g");
        assert_eq!(args.last().map(String::as_str), Some("h.edn"));
        let c = adya_cmd(Path::new("adya"), Path::new("h.edn"));
        assert_eq!(c.get_args().count(), 6);
        if std::env::var_os("ANOMALY_ELLE_JAR").is_none() {
            assert!(elle_parts().unwrap_err().contains("ANOMALY_ELLE_JAR"));
        }
    }
}
