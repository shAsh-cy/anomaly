//! The soundness harness: run a checker and the oracle on the same
//! histories and count disagreements.
//!
//! A soundness violation is a history and model where the checker says
//! "inconsistent" and the oracle says "consistent". The oracle answering
//! `TooLarge` is counted separately and is not a violation (nor evidence of
//! soundness). Completeness, the fraction of oracle-inconsistent cases the
//! checker also flags, is reported per family and is not a gate.

use crate::{OracleLimits, OracleVerdict, decide};
use anomaly_history::Family;
use anomaly_history::io::{History, write_history};

/// Violating histories kept for replay.
pub const KEEP_VIOLATIONS: usize = 5;

/// Counts for one model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelStats {
    /// Model name.
    pub model: String,
    /// Histories the checker called inconsistent.
    pub checker_inconsistent: u64,
    /// Histories the oracle called inconsistent.
    pub oracle_inconsistent: u64,
    /// Histories the oracle could not decide within its limits.
    pub oracle_too_large: u64,
    /// Inconsistent according to both.
    pub both_inconsistent: u64,
    /// Checker inconsistent, oracle consistent.
    pub violations: u64,
}

/// Completeness counts for one workload family, over all models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyStats {
    /// Family from the history header.
    pub family: Family,
    /// (history, model) pairs the oracle called inconsistent.
    pub oracle_inconsistent: u64,
    /// Of those, pairs the checker also called inconsistent.
    pub checker_also: u64,
}

impl FamilyStats {
    /// Completeness in per mille, if the oracle found anything.
    pub fn completeness_permille(&self) -> Option<u64> {
        (self.oracle_inconsistent > 0).then(|| self.checker_also * 1000 / self.oracle_inconsistent)
    }
}

/// A kept soundness violation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// Model the checker wrongly ruled out.
    pub model: String,
    /// The history as JSONL, for replay.
    pub jsonl: String,
}

/// Result of a soundness run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundnessStats {
    /// Histories examined.
    pub histories: u64,
    /// Per model, in the order given.
    pub models: Vec<ModelStats>,
    /// Per family seen.
    pub families: Vec<FamilyStats>,
    /// The first `KEEP_VIOLATIONS` violations.
    pub kept: Vec<Violation>,
}

impl SoundnessStats {
    /// Total soundness violations over all models.
    pub fn violations(&self) -> u64 {
        self.models.iter().map(|m| m.violations).sum()
    }
}

/// Run `checker` and the oracle on every history for every model.
///
/// `checker` returns, per model name, whether it found the history
/// inconsistent with that model; a model it does not list counts as "not
/// inconsistent".
pub fn soundness_run<I, F>(
    histories: I,
    checker: F,
    models: &[&str],
    limits: &OracleLimits,
) -> SoundnessStats
where
    I: IntoIterator<Item = History>,
    F: Fn(&History) -> Vec<(String, bool)>,
{
    let mut st = SoundnessStats {
        models: models
            .iter()
            .map(|m| ModelStats {
                model: (*m).to_string(),
                ..ModelStats::default()
            })
            .collect(),
        ..SoundnessStats::default()
    };
    for h in histories {
        st.histories += 1;
        let said = checker(&h);
        for (i, &m) in models.iter().enumerate() {
            let checker_bad = said.iter().any(|(name, bad)| name == m && *bad);
            let oracle = decide(&h, m, limits);
            record(&mut st, i, &h, checker_bad, oracle);
        }
    }
    st
}

fn record(
    st: &mut SoundnessStats,
    i: usize,
    h: &History,
    checker_bad: bool,
    oracle: OracleVerdict,
) {
    let family = h.header.workload;
    let Some(ms) = st.models.get_mut(i) else {
        return;
    };
    ms.checker_inconsistent += u64::from(checker_bad);
    match oracle {
        OracleVerdict::Inconsistent => {
            ms.oracle_inconsistent += 1;
            ms.both_inconsistent += u64::from(checker_bad);
        }
        OracleVerdict::TooLarge | OracleVerdict::UnknownModel => ms.oracle_too_large += 1,
        OracleVerdict::Consistent => {
            if checker_bad {
                ms.violations += 1;
                if st.kept.len() < KEEP_VIOLATIONS {
                    let model = ms.model.clone();
                    st.kept.push(Violation {
                        model,
                        jsonl: write_history(h),
                    });
                }
            }
        }
    }
    if oracle == OracleVerdict::Inconsistent {
        let pos = st.families.iter().position(|f| f.family == family);
        let fs = if let Some(p) = pos {
            &mut st.families[p]
        } else {
            st.families.push(FamilyStats {
                family,
                oracle_inconsistent: 0,
                checker_also: 0,
            });
            let last = st.families.len() - 1;
            &mut st.families[last]
        };
        fs.oracle_inconsistent += 1;
        fs.checker_also += u64::from(checker_bad);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{HistoryBuilder, ap, ins, r};
    use anomaly_history::OpType;

    fn lost_update() -> History {
        let mut b = HistoryBuilder::new(Family::D);
        b.txn(0, OpType::Ok, vec![ins(1, 1, 0, 0)]);
        b.concurrent(
            1,
            vec![
                (OpType::Ok, vec![r(1, &[1]), ap(1, 2)]),
                (OpType::Ok, vec![r(1, &[1]), ap(1, 3)]),
            ],
        );
        b.txn(3, OpType::Ok, vec![r(1, &[1, 2, 3])]);
        b.build()
    }

    #[test]
    fn counts_violations_and_completeness() {
        let models = ["read-committed", "snapshot-isolation", "bogus"];
        let always = |_: &History| {
            vec![
                ("read-committed".to_string(), true),
                ("snapshot-isolation".to_string(), true),
            ]
        };
        let st = soundness_run(
            vec![lost_update()],
            always,
            &models,
            &OracleLimits::default(),
        );
        assert_eq!(st.histories, 1);
        // Lost update is fine under read committed: the checker is wrong.
        assert_eq!(st.models[0].violations, 1);
        assert_eq!(st.models[1].violations, 0);
        assert_eq!(st.models[1].both_inconsistent, 1);
        assert_eq!(st.models[2].oracle_too_large, 1);
        assert_eq!(st.violations(), 1);
        assert_eq!(st.kept.len(), 1);
        assert_eq!(st.kept[0].model, "read-committed");
        assert_eq!(st.families[0].completeness_permille(), Some(1000));
        let never = |_: &History| Vec::new();
        let st = soundness_run(
            vec![lost_update(); 2],
            never,
            &models[..2],
            &OracleLimits::default(),
        );
        assert_eq!(st.violations(), 0);
        assert_eq!(st.families[0].oracle_inconsistent, 2);
        assert_eq!(st.families[0].completeness_permille(), Some(0));
        let none = FamilyStats {
            family: Family::A,
            oracle_inconsistent: 0,
            checker_also: 0,
        };
        assert_eq!(none.completeness_permille(), None);
    }
}
