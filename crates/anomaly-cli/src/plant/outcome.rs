//! Checking one history with every checker.

use crate::oracles::{Adya, ELLE_ABSENT, Elle, ExtStatus, ExtVerdict};
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::{Report, Verdict};
use serde_json::{Value, json};
use std::time::Instant;

/// Anomaly's result on one history.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreOutcome {
    /// The claimed model is violated.
    pub detected: bool,
    /// Every model the history violates.
    pub violated: Vec<String>,
    /// Classes of the anomalies that violate the claimed model.
    pub classes: Vec<String>,
    /// Classes of every reported anomaly.
    pub all_classes: Vec<String>,
    /// Shortest detecting prefix, in history operations.
    pub first_ops: Option<u64>,
    /// Wall time of the full check.
    pub seconds: f64,
}

/// An external checker's result on one history.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtOutcome {
    /// Verdict on the full history.
    pub verdict: ExtVerdict,
    /// Shortest detecting prefix, in history operations.
    pub first_ops: Option<u64>,
}

impl ExtOutcome {
    /// Whether the checker reported the claimed model violated.
    pub fn detected(&self) -> bool {
        self.verdict.status == ExtStatus::Invalid
    }

    fn to_json(&self) -> Value {
        let mut v = self.verdict.to_json();
        v["first_ops"] = json!(self.first_ops);
        v
    }
}

/// Every checker's result on one history.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// Operations in the history.
    pub ops: u64,
    /// Anomaly.
    pub core: CoreOutcome,
    /// adya on the item projection.
    pub adya: ExtOutcome,
    /// Elle on the item projection.
    pub elle: ExtOutcome,
}

impl Outcome {
    /// Deterministic JSON.
    pub fn to_json(&self) -> Value {
        json!({
            "ops": self.ops,
            "anomaly": {"detected": self.core.detected, "violated_models": self.core.violated,
                        "classes": self.core.classes, "all_classes": self.core.all_classes,
                        "first_ops": self.core.first_ops},
            "adya": self.adya.to_json(),
            "elle": self.elle.to_json(),
        })
    }

    /// Timings JSON.
    pub fn timing_json(&self) -> Value {
        json!({"anomaly_seconds": self.core.seconds, "adya_seconds": self.adya.verdict.seconds,
               "elle_seconds": self.elle.verdict.seconds})
    }
}

/// External checkers available to a harness.
pub struct Checkers {
    /// adya, if installed.
    pub adya: Option<Adya>,
    /// Elle, if its jar is configured.
    pub elle: Option<Elle>,
}

fn prefix(h: &History, n: usize) -> History {
    History {
        header: h.header.clone(),
        ops: h.ops[..n.min(h.ops.len())].to_vec(),
    }
}

/// Shortest prefix (in operations) on which `detects` holds, by bisection
/// over prefix lengths. Bisection assumes that a detecting prefix stays
/// detecting when extended; the result is an upper bound otherwise.
pub fn first_detection(h: &History, detects: impl Fn(&History) -> bool) -> u64 {
    let (mut lo, mut hi) = (0usize, h.ops.len());
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if detects(&prefix(h, mid)) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi as u64
}

fn names(r: &Report, ids: Option<&[u32]>) -> Vec<String> {
    let mut v: Vec<String> = r
        .anomalies
        .iter()
        .filter(|a| ids.is_none_or(|ids| ids.contains(&a.id)))
        .map(|a| a.name.clone())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Whether Anomaly finds `h` inconsistent with `model`.
pub fn core_detects(h: &History, model: &str) -> bool {
    let r = check(
        h,
        &CheckOptions {
            models: vec![model.to_string()],
            ..CheckOptions::default()
        },
    );
    r.models.iter().any(|m| m.verdict == Verdict::Inconsistent)
}

/// Run Anomaly on `h` against every model and find the shortest
/// detecting prefix for `claimed`.
pub fn core(h: &History, claimed: &str) -> CoreOutcome {
    let t0 = Instant::now();
    let r = check(h, &CheckOptions::default());
    let seconds = t0.elapsed().as_secs_f64();
    let violated: Vec<String> = r
        .models
        .iter()
        .filter(|m| m.verdict == Verdict::Inconsistent)
        .map(|m| m.model.clone())
        .collect();
    let claimed_ids = r
        .models
        .iter()
        .find(|m| m.model == claimed)
        .filter(|m| m.verdict == Verdict::Inconsistent)
        .map(|m| m.anomalies.clone());
    let detected = claimed_ids.is_some();
    CoreOutcome {
        detected,
        classes: claimed_ids.map_or_else(Vec::new, |ids| names(&r, Some(&ids))),
        all_classes: names(&r, None),
        violated,
        first_ops: detected.then(|| first_detection(h, |p| core_detects(p, claimed))),
        seconds,
    }
}

/// Run an external checker and, on detection, bisect for the first prefix.
fn external(h: &History, run: impl Fn(&History) -> ExtVerdict) -> ExtOutcome {
    let verdict = run(h);
    let first_ops = (verdict.status == ExtStatus::Invalid)
        .then(|| first_detection(h, |p| run(p).status == ExtStatus::Invalid));
    ExtOutcome { verdict, first_ops }
}

/// Check `h` with every checker against `claimed`.
pub fn check_all(h: &History, claimed: &str, ck: &Checkers) -> Outcome {
    let adya = match &ck.adya {
        Some(a) => external(h, |p| a.check(p, claimed)),
        None => ExtOutcome {
            verdict: ExtVerdict::not_run("adya not installed"),
            first_ops: None,
        },
    };
    let elle = match &ck.elle {
        Some(e) => external(h, |p| e.check(p, claimed)),
        None => ExtOutcome {
            verdict: ExtVerdict::not_run(ELLE_ABSENT),
            first_ops: None,
        },
    };
    Outcome {
        ops: h.ops.len() as u64,
        core: core(h, claimed),
        adya,
        elle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plant::config::{Config, WorkloadKey, run};
    use anomaly_refdb::{Level, Mutation};

    #[test]
    fn detects_a_planted_bug_and_bisects() {
        let c = Config {
            level: Level::ReadCommitted,
            workload: WorkloadKey("d"),
        };
        let h = run(c, Some(Mutation::B6AbortLeak), 0, 80);
        let ck = Checkers {
            adya: None,
            elle: None,
        };
        let o = check_all(&h, "read-committed", &ck);
        assert!(o.core.detected, "{:?}", o.core);
        let first = o.core.first_ops.unwrap();
        assert!(first > 0 && first <= o.ops);
        assert!(core_detects(
            &prefix(&h, usize::try_from(first).unwrap()),
            "read-committed"
        ));
        assert_eq!(o.adya.verdict.status, ExtStatus::NotRun);
        assert!(!o.adya.detected());
        assert_eq!(o.to_json()["elle"]["status"], "not-run");
        assert!(o.timing_json()["anomaly_seconds"].is_number());
        assert_eq!(first_detection(&h, |_| true), 1);
    }
}
