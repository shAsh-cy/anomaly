//! Budget enforcement: a persisted usage ledger per target and period
//! (`<budget dir>/<target>.json`, one directory per user, see
//! [`user_budget_dir`]), a cost model that estimates what a transaction
//! consumes, and a pacer that caps transactions per second.
//!
//! A ledger holds `<target>.lock` for as long as it is open, so only one
//! run per target and user spends the budget at a time; `max_tps` is
//! therefore a per-target rate as well as a per-run one.

use crate::clock::UtcStamp;
use crate::error::RunnerError;
use crate::lock::LockFile;
use anomaly_history::Mop;
use anomaly_target::{Budget, BudgetPeriod, Usage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::time::Instant;

/// How usage is estimated for a hosted target. Estimates round up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostModel {
    /// Rows billed per write micro-operation.
    pub rows_per_write: u64,
    /// Requests billed per transaction.
    pub requests_per_txn: u64,
    /// Compute size in milli-CU billed for every hour of wall time; 0
    /// when compute is not billed.
    pub milli_cu: u64,
    /// Wall time billed once per run on top of the run itself (the time a
    /// compute stays awake after the last query).
    pub idle_tail: Duration,
    /// Egress bytes billed per transaction on top of its JSON size.
    pub egress_overhead: u64,
}

impl Default for CostModel {
    fn default() -> Self {
        CostModel {
            rows_per_write: 1,
            requests_per_txn: 1,
            milli_cu: 0,
            idle_tail: Duration::ZERO,
            egress_overhead: 512,
        }
    }
}

impl CostModel {
    /// Usage charged before a transaction is sent: rows and requests,
    /// including the cleanup delete of every row it may insert, so that
    /// cleanup never takes a run past its budget.
    pub fn before(&self, txn: &[Mop]) -> Usage {
        let writes = txn.iter().filter(|m| m.written_token().is_some()).count() as u64;
        let inserts = txn
            .iter()
            .filter(|m| matches!(m, Mop::Ins { .. } | Mop::Ups { .. }))
            .count() as u64;
        Usage {
            rows_written: (writes + inserts) * self.rows_per_write,
            requests: self.requests_per_txn,
            milli_cu_hours: 0,
            egress_bytes: 0,
        }
    }

    /// Egress charged after a transaction, from the size of what came back.
    pub fn egress(&self, txn: &[Mop]) -> u64 {
        let body = serde_json::to_string(txn).map_or(0, |s| s.len() as u64);
        body + self.egress_overhead
    }

    /// Compute in milli-CU-hours for `wall` time, rounded up.
    pub fn compute(&self, wall: Duration) -> u64 {
        let ms = u64::try_from(wall.as_millis()).unwrap_or(u64::MAX);
        self.milli_cu.saturating_mul(ms).div_ceil(3_600_000)
    }
}

fn add(a: &Usage, b: &Usage) -> Usage {
    Usage {
        rows_written: a.rows_written.saturating_add(b.rows_written),
        requests: a.requests.saturating_add(b.requests),
        milli_cu_hours: a.milli_cu_hours.saturating_add(b.milli_cu_hours),
        egress_bytes: a.egress_bytes.saturating_add(b.egress_bytes),
    }
}

/// The axis on which `used` exceeds the limit, if any.
fn over(budget: &Budget, used: &Usage) -> Option<&'static str> {
    let ex = |lim: Option<u64>, v: u64| lim.is_some_and(|l| v > l);
    if ex(budget.rows_written, used.rows_written) {
        Some("rows written")
    } else if ex(budget.requests, used.requests) {
        Some("requests")
    } else if ex(budget.milli_cu_hours, used.milli_cu_hours) {
        Some("compute")
    } else if ex(budget.egress_bytes, used.egress_bytes) {
        Some("egress")
    } else {
        None
    }
}

/// Usage charged to one run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunCharge {
    /// Run directory name.
    pub run: String,
    /// Usage charged.
    pub usage: Usage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LedgerFile {
    target: String,
    period: BudgetPeriod,
    key: String,
    usage: Usage,
    runs: Vec<RunCharge>,
}

/// Usage for one target in the current period, persisted on every charge.
#[derive(Debug)]
pub struct Ledger {
    path: PathBuf,
    _lock: LockFile,
    budget: Budget,
    file: LedgerFile,
    run: RunCharge,
}

impl Ledger {
    /// Load (or start) the ledger in `dir` for `target` and hold its lock
    /// until dropped. Refuses while another run holds it. Usage from an
    /// earlier period is discarded.
    pub fn open(
        dir: &Path,
        target: &str,
        budget: &Budget,
        now: &UtcStamp,
        run: &str,
    ) -> Result<Self, RunnerError> {
        let key = match budget.period {
            BudgetPeriod::Day => now.day_key(),
            BudgetPeriod::Month => now.month_key(),
        };
        std::fs::create_dir_all(dir).map_err(|e| RunnerError::Io(e.to_string()))?;
        let lock = LockFile::acquire(&dir.join(format!("{target}.lock")))?;
        let path = dir.join(format!("{target}.json"));
        let fresh = LedgerFile {
            target: target.to_string(),
            period: budget.period,
            key: key.clone(),
            usage: Usage::default(),
            runs: Vec::new(),
        };
        let file = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let f: LedgerFile = serde_json::from_str(&text)
                    .map_err(|e| RunnerError::Io(format!("budget file {}: {e}", path.display())))?;
                if f.key == key && f.period == budget.period {
                    f
                } else {
                    fresh
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fresh,
            Err(e) => {
                return Err(RunnerError::Io(format!(
                    "budget file {}: {e}",
                    path.display()
                )));
            }
        };
        let run = RunCharge {
            run: run.to_string(),
            usage: Usage::default(),
        };
        Ok(Ledger {
            path,
            _lock: lock,
            budget: budget.clone(),
            file,
            run,
        })
    }

    /// Usage so far in the period.
    pub fn usage(&self) -> &Usage {
        &self.file.usage
    }

    /// Usage charged to this run.
    pub fn run_usage(&self) -> &Usage {
        &self.run.usage
    }

    /// Period key, for example `2026-12-14`.
    pub fn key(&self) -> &str {
        &self.file.key
    }

    /// The axis on which the period's budget is spent, if any.
    pub fn exhausted(&self) -> Option<&'static str> {
        self.budget.exhausted(&self.file.usage)
    }

    /// Charge `cost` if the result stays within budget; otherwise charge
    /// nothing and name the axis that would be exceeded.
    pub fn try_charge(&mut self, cost: &Usage) -> Result<(), String> {
        let next = add(&self.file.usage, cost);
        if let Some(axis) = over(&self.budget, &next) {
            return Err(format!(
                "{axis} for {} would exceed the budget",
                self.file.key
            ));
        }
        self.charge(cost);
        Ok(())
    }

    /// Charge unconditionally (costs already incurred, such as egress
    /// and cleanup).
    pub fn charge(&mut self, cost: &Usage) {
        self.file.usage = add(&self.file.usage, cost);
        self.run.usage = add(&self.run.usage, cost);
    }

    /// Write the ledger, including this run's charge.
    pub fn persist(&self) -> Result<(), RunnerError> {
        let mut f = self.file.clone();
        f.runs.retain(|r| r.run != self.run.run);
        f.runs.push(self.run.clone());
        let text = serde_json::to_string_pretty(&f).map_err(|e| RunnerError::Io(e.to_string()))?;
        let tmp = self
            .path
            .with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, text)
            .and_then(|()| std::fs::rename(&tmp, &self.path))
            .map_err(|e| RunnerError::Io(format!("budget file {}: {e}", self.path.display())))
    }
}

/// The per-user ledger directory: `$XDG_STATE_HOME/anomaly/budget`, or
/// `$HOME/.local/state/anomaly/budget` when `XDG_STATE_HOME` is unset,
/// empty or relative. Every checkout and working directory of the same
/// user shares it, so budgets are not multiplied by worktrees.
pub fn user_budget_dir() -> Result<PathBuf, RunnerError> {
    budget_dir_from(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME")).ok_or_else(|| {
        RunnerError::Budget("neither XDG_STATE_HOME nor HOME is set; no budget directory".into())
    })
}

fn budget_dir_from(
    xdg: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let abs = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
    xdg.and_then(abs)
        .or_else(|| home.and_then(abs).map(|h| h.join(".local/state")))
        .map(|d| d.join("anomaly/budget"))
}

/// Spaces transactions so that a run never exceeds `max_tps`.
#[derive(Debug)]
pub struct Pacer {
    interval: Duration,
    next: tokio::sync::Mutex<Instant>,
}

impl Pacer {
    /// A pacer for `max_tps` transactions per second across all processes.
    pub fn new(max_tps: f64) -> Option<Self> {
        (max_tps.is_finite() && max_tps > 0.0).then(|| Pacer {
            interval: Duration::from_secs_f64(1.0 / max_tps),
            next: tokio::sync::Mutex::new(Instant::now()),
        })
    }

    /// Wait for the next slot.
    pub async fn acquire(&self) {
        let at = {
            let mut next = self.next.lock().await;
            let at = (*next).max(Instant::now());
            *next = at + self.interval;
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> Budget {
        Budget {
            period: BudgetPeriod::Day,
            rows_written: Some(10),
            requests: Some(100),
            milli_cu_hours: Some(5),
            egress_bytes: Some(10_000),
            max_tps: 5.0,
        }
    }

    #[test]
    fn costs() {
        let m = CostModel {
            rows_per_write: 2,
            milli_cu: 2000,
            ..CostModel::default()
        };
        let txn = [
            Mop::Ap {
                tbl: 0,
                id: 1,
                tok: 1,
            },
            Mop::R {
                tbl: 0,
                id: 1,
                lock: false,
                out: None,
            },
        ];
        let u = m.before(&txn);
        assert_eq!((u.rows_written, u.requests), (2, 1));
        // An insert also reserves its cleanup delete.
        let ins = [Mop::Ins {
            tbl: 0,
            id: 2,
            tok: 2,
            attr: 0,
            wbit: 0,
            grp: 0,
        }];
        assert_eq!(m.before(&ins).rows_written, 4);
        assert!(m.egress(&txn) > 512);
        assert_eq!(m.compute(Duration::from_secs(3600)), 2000);
        assert_eq!(m.compute(Duration::from_millis(1)), 1);
        assert_eq!(CostModel::default().compute(Duration::from_secs(10)), 0);
    }

    #[test]
    fn ledger_persists_and_refuses() {
        let dir = std::env::temp_dir().join(format!("anomaly-ledger-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let now = UtcStamp::from_unix(1_797_262_212);
        let mut l = Ledger::open(&dir, "d1", &budget(), &now, "run1").unwrap();
        assert_eq!(l.key(), "2026-12-14");
        let six = Usage {
            rows_written: 6,
            ..Usage::default()
        };
        l.try_charge(&six).unwrap();
        assert!(l.try_charge(&six).is_err());
        l.persist().unwrap();
        drop(l);
        let l2 = Ledger::open(&dir, "d1", &budget(), &now, "run2").unwrap();
        assert_eq!(l2.usage().rows_written, 6);
        assert_eq!(l2.exhausted(), None);
        drop(l2);
        let mut l3 = Ledger::open(&dir, "d1", &budget(), &now, "run3").unwrap();
        l3.charge(&Usage {
            rows_written: 4,
            ..Usage::default()
        });
        assert_eq!(l3.exhausted(), Some("rows written"));
        assert_eq!(l3.run_usage().rows_written, 4);
        drop(l3);
        // A new day starts from zero.
        let tomorrow = UtcStamp::from_unix(1_797_262_212 + 86_400);
        assert_eq!(
            Ledger::open(&dir, "d1", &budget(), &tomorrow, "r")
                .unwrap()
                .usage()
                .rows_written,
            0
        );
        for (axis, u) in [
            (
                "requests",
                Usage {
                    requests: 101,
                    ..Usage::default()
                },
            ),
            (
                "compute",
                Usage {
                    milli_cu_hours: 6,
                    ..Usage::default()
                },
            ),
            (
                "egress",
                Usage {
                    egress_bytes: 10_001,
                    ..Usage::default()
                },
            ),
        ] {
            assert_eq!(over(&budget(), &u), Some(axis));
        }
        std::fs::write(dir.join("bad.json"), "{").unwrap();
        assert!(Ledger::open(&dir, "bad", &budget(), &now, "r").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_ledgers_share_one_budget() {
        // Two runs used to read the file once each and both spend the
        // whole limit. Now the second waits for (or is refused by) the
        // first, and sees what it charged.
        let dir = std::env::temp_dir().join(format!("anomaly-ledger-c-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let now = UtcStamp::from_unix(1_797_262_212);
        let a = Ledger::open(&dir, "d1", &budget(), &now, "a").unwrap();
        let refused = Ledger::open(&dir, "d1", &budget(), &now, "b").unwrap_err();
        assert!(matches!(refused, RunnerError::Budget(ref m) if m.contains("d1.lock")));
        assert!(Ledger::open(&dir, "do", &budget(), &now, "c").is_ok());
        drop(a);
        let one = Usage {
            rows_written: 1,
            ..Usage::default()
        };
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let dir = dir.clone();
                let one = one.clone();
                std::thread::spawn(move || {
                    let mut charged = 0u64;
                    for _ in 0..200 {
                        let Ok(mut l) = Ledger::open(&dir, "d1", &budget(), &now, &format!("t{i}"))
                        else {
                            std::thread::yield_now();
                            continue;
                        };
                        while l.try_charge(&one).is_ok() {
                            charged += 1;
                            if charged.is_multiple_of(3) {
                                break;
                            }
                        }
                        l.persist().unwrap();
                    }
                    charged
                })
            })
            .collect();
        let total: u64 = handles.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(total, 10);
        let l = Ledger::open(&dir, "d1", &budget(), &now, "z").unwrap();
        assert_eq!(l.usage().rows_written, 10);
        drop(l);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn budget_dir_per_user() {
        use std::ffi::OsString;
        let p = |s: &str| Some(OsString::from(s));
        assert_eq!(
            budget_dir_from(p("/x/state"), p("/home/u")),
            Some(PathBuf::from("/x/state/anomaly/budget"))
        );
        assert_eq!(
            budget_dir_from(p("relative"), p("/home/u")),
            Some(PathBuf::from("/home/u/.local/state/anomaly/budget"))
        );
        assert_eq!(
            budget_dir_from(p(""), p("/home/u")),
            Some(PathBuf::from("/home/u/.local/state/anomaly/budget"))
        );
        assert_eq!(budget_dir_from(None, p("rel")), None);
        assert_eq!(budget_dir_from(None, None), None);
        assert!(user_budget_dir().is_ok_and(|d| d.ends_with("anomaly/budget")));
    }

    #[tokio::test]
    async fn pacer_spaces_calls() {
        assert!(Pacer::new(0.0).is_none());
        let p = Pacer::new(100.0).unwrap();
        let t = Instant::now();
        for _ in 0..5 {
            p.acquire().await;
        }
        assert!(t.elapsed() >= Duration::from_millis(40));
    }
}
