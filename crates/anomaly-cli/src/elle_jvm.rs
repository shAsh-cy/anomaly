//! elle-cli in long-lived JVMs. Each JVM runs `tools/oracles/elle-batch.clj`
//! (embedded in the binary), which parses elle-cli's own command-line
//! options and checks one history file per request with elle-cli's own
//! reader and `check-history`, so a verdict equals that of a separate
//! `java -jar elle-cli.jar ARGS` run without paying JVM start-up per
//! history.
//!
//! Every request has a timeout: when it passes, the JVM is killed and the
//! result is [`ExtStatus::Timeout`]. Every JVM has a heap limit (`-Xmx`)
//! and exits on the first `OutOfMemoryError`; the result is then
//! [`ExtStatus::OutOfMemory`]. Either way the next request starts a fresh
//! JVM. Idle JVMs are kept in a pool (one per concurrent caller) and
//! killed when the [`Elle`] is dropped.

use crate::elle_session::JVM_FLAGS;
pub use crate::elle_session::{ElleConfig, without_index};
use crate::elle_session::{Session, start_status};
use crate::oracles::{ExtStatus, ExtVerdict, scratch_file};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The batch driver, written to the scratch directory at start.
const DRIVER: &str = include_str!("../../../tools/oracles/elle-batch.clj");

/// Models whose Elle analyses use the same dependency graph (plain,
/// with process order, with real-time order; `elle.txn/additional-graphs`),
/// each with the strongest of them, which Elle's model lattice says
/// implies the others. [`Elle::check_models`] runs Elle once per group.
pub const GROUPS: [(&str, &[&str]); 3] = [
    (
        "serializable",
        &[
            "read-uncommitted",
            "read-committed",
            "repeatable-read",
            "snapshot-isolation",
            "serializable",
        ],
    ),
    (
        "strong-session-serializable",
        &[
            "strong-session-snapshot-isolation",
            "strong-session-serializable",
        ],
    ),
    ("strict-serializable", &["strict-serializable"]),
];

/// One Elle result with Elle's consistency-model boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct ElleRun {
    /// Verdict, anomaly types and wall time.
    pub verdict: ExtVerdict,
    /// Models Elle rules out directly (`:not`).
    pub not: Vec<String>,
    /// Models ruled out by implication (`:also-not`).
    pub also_not: Vec<String>,
    /// Time Elle spent reading and checking, measured inside the JVM.
    pub elle_ms: Option<f64>,
    /// Verdicts derived for the requested models (see
    /// [`Elle::check_models`]).
    pub models: Vec<(String, ExtVerdict)>,
}

impl ElleRun {
    /// A run without a verdict.
    pub fn failed(status: ExtStatus, note: String, seconds: f64) -> ElleRun {
        ElleRun {
            verdict: ExtVerdict {
                status,
                anomalies: Vec::new(),
                note,
                seconds,
            },
            not: Vec::new(),
            also_not: Vec::new(),
            elle_ms: None,
            models: Vec::new(),
        }
    }
}

/// Wall time and status of one Elle check, for benchmarks.
#[derive(Debug, Clone, PartialEq)]
pub struct ElleTiming {
    /// Request to verdict; with `cold`, JVM start-up included.
    pub wall: Duration,
    /// Time Elle spent reading and checking, measured inside the JVM.
    pub elle_ms: Option<f64>,
    /// Outcome (`Timeout` and `OutOfMemory` included).
    pub status: ExtStatus,
}

/// elle-cli, when `ANOMALY_ELLE_JAR` names its standalone jar.
pub struct Elle {
    jar: PathBuf,
    java: PathBuf,
    scratch: PathBuf,
    driver: PathBuf,
    cfg: ElleConfig,
    pool: Mutex<Vec<Session>>,
}

impl std::fmt::Debug for Elle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Elle")
            .field("jar", &self.jar)
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl Elle {
    /// elle-cli from `ANOMALY_ELLE_JAR`, run with `java` from `JAVA_HOME`
    /// or `PATH`, limits from [`ElleConfig::from_env`].
    pub fn find(scratch: &Path) -> Option<Elle> {
        let jar = PathBuf::from(std::env::var_os("ANOMALY_ELLE_JAR")?);
        if !jar.is_file() {
            return None;
        }
        let java = std::env::var_os("JAVA_HOME")
            .map(|h| PathBuf::from(h).join("bin/java"))
            .filter(|p| p.exists())
            .or_else(|| crate::oracles::locate("ANOMALY_JAVA", "java"))?;
        std::fs::create_dir_all(scratch).ok()?;
        let driver = scratch_file(scratch, "clj");
        std::fs::write(&driver, DRIVER).ok()?;
        Some(Elle {
            jar,
            java,
            scratch: scratch.to_path_buf(),
            driver,
            cfg: ElleConfig::from_env(),
            pool: Mutex::new(Vec::new()),
        })
    }

    /// The same Elle with other limits.
    #[must_use]
    pub fn with_config(mut self, cfg: ElleConfig) -> Elle {
        self.cfg = cfg;
        self
    }

    /// Current limits.
    pub fn config(&self) -> &ElleConfig {
        &self.cfg
    }

    /// elle-cli's commit, from the `COMMIT` file `install-elle.sh` writes
    /// beside the jar.
    pub fn version(&self) -> String {
        let commit = self
            .jar
            .parent()
            .and_then(|d| std::fs::read_to_string(d.join("COMMIT")).ok())
            .map_or_else(|| "unknown".to_string(), |s| s.trim().to_string());
        format!("elle-cli commit {commit}")
    }

    /// Check the item projection of `h` against `model`.
    pub fn check(&self, h: &anomaly_history::io::History, model: &str) -> ExtVerdict {
        self.check_full(h, model).verdict
    }

    /// Like [`Elle::check`], with Elle's model boundary.
    pub fn check_full(&self, h: &anomaly_history::io::History, model: &str) -> ElleRun {
        self.check_projection(h, &self.list_append_args(model), &[])
    }

    /// Verdicts for every model in `models`, from one Elle run per group of
    /// [`GROUPS`] instead of one per model: each group's run is against its
    /// strongest model, and each member's verdict is derived from the
    /// anomalies that run found with Elle's own rule (see
    /// `tools/oracles/elle-batch.clj`). A model outside every group gets a
    /// run of its own. A run without a verdict (timeout, out of memory,
    /// error) gives that status to every member. Results are in the order
    /// of `models`.
    pub fn check_models(
        &self,
        h: &anomaly_history::io::History,
        models: &[&str],
    ) -> Vec<(String, ExtVerdict)> {
        let mut got: Vec<(String, ExtVerdict)> = Vec::new();
        let mut plan: Vec<(&str, Vec<String>)> = GROUPS
            .iter()
            .map(|(top, members)| {
                let m = members.iter().filter(|m| models.contains(m));
                (*top, m.map(ToString::to_string).collect::<Vec<_>>())
            })
            .filter(|(_, m)| !m.is_empty())
            .collect();
        for m in models {
            if !GROUPS.iter().any(|(_, g)| g.contains(m)) {
                plan.push((m, vec![(*m).to_string()]));
            }
        }
        for (top, members) in plan {
            let run = self.check_projection(h, &self.list_append_args(top), &members);
            if run.models.len() == members.len() {
                got.extend(run.models);
            } else {
                got.extend(members.into_iter().map(|m| (m, run.verdict.clone())));
            }
        }
        models
            .iter()
            .filter_map(|m| got.iter().find(|(n, _)| n == m).cloned())
            .collect()
    }

    fn check_projection(
        &self,
        h: &anomaly_history::io::History,
        args: &[String],
        models: &[String],
    ) -> ElleRun {
        let edn = match crate::convert_cmd::item_edn(h) {
            Ok(e) => without_index(&e),
            Err(e) => {
                return ElleRun::failed(
                    ExtStatus::NotRun,
                    format!("no item projection: {e:#}"),
                    0.0,
                );
            }
        };
        let file = scratch_file(&self.scratch, "edn");
        if let Err(e) = std::fs::write(&file, edn) {
            return ElleRun::failed(
                ExtStatus::Error,
                format!("writing {}: {e}", file.display()),
                0.0,
            );
        }
        let r = self.check_file_models(&file, args, models);
        let _ = std::fs::remove_file(&file);
        r
    }

    /// elle-cli arguments for a list-append check against `model`.
    pub fn list_append_args(&self, model: &str) -> Vec<String> {
        let mut a: Vec<String> = ["--model", "list-append", "--consistency-models", model]
            .iter()
            .map(ToString::to_string)
            .collect();
        if let Some(ms) = self.cfg.cycle_search_ms {
            a.push("--cycle-search-timeout".into());
            a.push(ms.to_string());
        }
        a
    }

    /// Check one history file with elle-cli arguments `args` (the file is
    /// appended), in a pooled JVM.
    pub fn check_file(&self, file: &Path, args: &[String]) -> ElleRun {
        self.check_file_models(file, args, &[])
    }

    fn check_file_models(&self, file: &Path, args: &[String], models: &[String]) -> ElleRun {
        let t0 = Instant::now();
        let mut s = match self.take() {
            Ok(s) => s,
            Err(e) => return ElleRun::failed(start_status(&e), e, t0.elapsed().as_secs_f64()),
        };
        let (run, alive) = s.request(file, args, models, self.cfg.timeout);
        if alive {
            self.pool
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(s);
        } else {
            s.kill();
        }
        run
    }

    /// Time one check of the item projection of `h` against `model`. With
    /// `cold`, a new JVM is started for it (start-up included in `wall`)
    /// and stopped after; otherwise a pooled, warm JVM is used.
    pub fn time_one(
        &self,
        h: &anomaly_history::io::History,
        model: &str,
        cold: bool,
    ) -> ElleTiming {
        if !cold {
            let t0 = Instant::now();
            let r = self.check_full(h, model);
            return timing(t0.elapsed(), &r);
        }
        let edn = match crate::convert_cmd::item_edn(h) {
            Ok(e) => without_index(&e),
            Err(e) => {
                let r = ElleRun::failed(ExtStatus::NotRun, format!("{e:#}"), 0.0);
                return timing(Duration::ZERO, &r);
            }
        };
        let file = scratch_file(&self.scratch, "edn");
        if let Err(e) = std::fs::write(&file, edn) {
            let r = ElleRun::failed(ExtStatus::Error, e.to_string(), 0.0);
            return timing(Duration::ZERO, &r);
        }
        let t0 = Instant::now();
        let r = match Session::spawn(self.command(), self.cfg.startup) {
            Ok(mut s) => {
                let args = self.list_append_args(model);
                let r = s.request(&file, &args, &[], self.cfg.timeout).0;
                s.kill();
                r
            }
            Err(e) => ElleRun::failed(start_status(&e), e, 0.0),
        };
        let wall = t0.elapsed();
        let _ = std::fs::remove_file(&file);
        timing(wall, &r)
    }

    fn take(&self) -> Result<Session, String> {
        let pooled = self
            .pool
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        match pooled {
            Some(s) => Ok(s),
            None => Session::spawn(self.command(), self.cfg.startup),
        }
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.java);
        c.arg(format!("-Xmx{}", self.cfg.heap))
            .args(JVM_FLAGS)
            .arg("-cp")
            .arg(&self.jar)
            .arg("clojure.main")
            .arg(&self.driver)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }
}

fn timing(wall: Duration, r: &ElleRun) -> ElleTiming {
    ElleTiming {
        wall,
        elle_ms: r.elle_ms,
        status: r.verdict.status,
    }
}

impl Drop for Elle {
    fn drop(&mut self) {
        let sessions =
            std::mem::take(&mut *self.pool.lock().unwrap_or_else(PoisonError::into_inner));
        for mut s in sessions {
            s.kill();
        }
        let _ = std::fs::remove_file(&self.driver);
    }
}

#[cfg(test)]
#[path = "elle_jvm_tests.rs"]
mod tests;
