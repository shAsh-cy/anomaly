//! The soundness gate over the syntactic set, on several threads.
//!
//! For every history, the checker runs once; the oracle runs for every
//! model the checker rules out (a soundness violation is one it finds
//! consistent) and, with `oracle_all`, for every other model too, which
//! measures completeness.

use super::SyntaxBounds;
use super::domain::for_each_history;
use super::skeleton::Skeletons;
use crate::soundness::{KEEP_VIOLATIONS, ModelStats, Violation};
use crate::{OracleLimits, OracleVerdict, decide};
use anomaly_history::io::{History, write_history};

/// Result of a run over the syntactic set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyntaxStats {
    /// Canonical skeletons.
    pub skeletons: u64,
    /// Histories.
    pub histories: u64,
    /// Per model. Without `oracle_all`, `oracle_inconsistent` counts only
    /// the histories the checker ruled out.
    pub models: Vec<ModelStats>,
    /// The first violations found.
    pub kept: Vec<Violation>,
}

impl SyntaxStats {
    /// Total soundness violations.
    pub fn violations(&self) -> u64 {
        self.models.iter().map(|m| m.violations).sum()
    }

    fn merge(&mut self, o: SyntaxStats) {
        self.skeletons += o.skeletons;
        self.histories += o.histories;
        for (a, b) in self.models.iter_mut().zip(o.models) {
            a.checker_inconsistent += b.checker_inconsistent;
            a.oracle_inconsistent += b.oracle_inconsistent;
            a.oracle_too_large += b.oracle_too_large;
            a.both_inconsistent += b.both_inconsistent;
            a.violations += b.violations;
        }
        for v in o.kept {
            if self.kept.len() < KEEP_VIOLATIONS {
                self.kept.push(v);
            }
        }
    }
}

/// Run `checker` and the oracle over the syntactic set of `b` on
/// `threads` threads. Deterministic: the counts do not depend on the
/// thread count; kept violations may come in another order.
pub fn syntax_gate<F>(
    b: &SyntaxBounds,
    checker: F,
    models: &[&str],
    limits: &OracleLimits,
    threads: usize,
    oracle_all: bool,
) -> SyntaxStats
where
    F: Fn(&History) -> Vec<(String, bool)> + Sync,
{
    let sk = Skeletons::new(b.clone());
    let threads = threads.max(1);
    let empty = || SyntaxStats {
        models: models
            .iter()
            .map(|m| ModelStats {
                model: (*m).to_string(),
                ..ModelStats::default()
            })
            .collect(),
        ..SyntaxStats::default()
    };
    let parts: Vec<SyntaxStats> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let (sk, checker, empty) = (&sk, &checker, &empty);
                s.spawn(move || {
                    let mut st = empty();
                    let mut idx = 0usize;
                    sk.for_each(&mut |plan| {
                        idx += 1;
                        if idx % threads != t {
                            return;
                        }
                        st.skeletons += 1;
                        for_each_history(&sk.bounds, plan, &mut |h| {
                            one(&mut st, h, checker, models, limits, oracle_all);
                        });
                    });
                    st
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| empty()))
            .collect()
    });
    let mut total = empty();
    for p in parts {
        total.merge(p);
    }
    total
}

fn one<F>(
    st: &mut SyntaxStats,
    h: &History,
    checker: &F,
    models: &[&str],
    limits: &OracleLimits,
    oracle_all: bool,
) where
    F: Fn(&History) -> Vec<(String, bool)>,
{
    st.histories += 1;
    let said = checker(h);
    for (i, &m) in models.iter().enumerate() {
        let bad = said.iter().any(|(name, b)| name == m && *b);
        let Some(ms) = st.models.get_mut(i) else {
            continue;
        };
        ms.checker_inconsistent += u64::from(bad);
        if !bad && !oracle_all {
            continue;
        }
        match decide(h, m, limits) {
            OracleVerdict::Inconsistent => {
                ms.oracle_inconsistent += 1;
                ms.both_inconsistent += u64::from(bad);
            }
            OracleVerdict::Consistent if bad => {
                ms.violations += 1;
                if st.kept.len() < KEEP_VIOLATIONS {
                    st.kept.push(Violation {
                        model: m.to_string(),
                        jsonl: write_history(h),
                    });
                }
            }
            OracleVerdict::Consistent => {}
            OracleVerdict::TooLarge | OracleVerdict::UnknownModel => ms.oracle_too_large += 1,
        }
    }
}
