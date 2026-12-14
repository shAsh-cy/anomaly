//! Aggregation of planted-bug runs per bug, family and checker.

use super::outcome::Outcome;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Detection counts for one checker over a set of runs.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    runs: u64,
    detected: u64,
    not_run: u64,
    errors: u64,
    predicted: u64,
    first_ops: Vec<u64>,
    classes: BTreeMap<String, u64>,
    seconds: Vec<f64>,
}

/// Which checker a tally is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// Anomaly.
    Core,
    /// adya.
    Adya,
    /// Elle.
    Elle,
}

/// Whether a reported class name is one of `predicted`, ignoring an order
/// suffix (`-process`, `-session`, `-realtime`).
pub fn matches_predicted(name: &str, predicted: &[&str]) -> bool {
    let base = ["-realtime", "-session", "-process"]
        .iter()
        .find_map(|s| name.strip_suffix(s))
        .unwrap_or(name);
    predicted.iter().any(|p| *p == name || *p == base)
}

/// Lower median.
pub fn median_u64(v: &[u64]) -> Option<u64> {
    let mut s = v.to_vec();
    s.sort_unstable();
    s.get(s.len().saturating_sub(1) / 2).copied()
}

/// Lower median of seconds.
pub fn median_f64(v: &[f64]) -> Option<f64> {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s.get(s.len().saturating_sub(1) / 2).copied()
}

impl Tally {
    /// Add one run.
    pub fn add(&mut self, o: &Outcome, which: Which, predicted: &[&str]) {
        self.runs += 1;
        let (detected, first, classes, secs, status) = match which {
            Which::Core => (
                o.core.detected,
                o.core.first_ops,
                &o.core.classes,
                o.core.seconds,
                None,
            ),
            Which::Adya => (
                o.adya.detected(),
                o.adya.first_ops,
                &o.adya.verdict.anomalies,
                o.adya.verdict.seconds,
                Some(o.adya.verdict.status),
            ),
            Which::Elle => (
                o.elle.detected(),
                o.elle.first_ops,
                &o.elle.verdict.anomalies,
                o.elle.verdict.seconds,
                Some(o.elle.verdict.status),
            ),
        };
        match status {
            Some(crate::oracles::ExtStatus::NotRun) => self.not_run += 1,
            Some(crate::oracles::ExtStatus::Error) => self.errors += 1,
            _ => {}
        }
        self.seconds.push(secs);
        if !detected {
            return;
        }
        self.detected += 1;
        self.first_ops.extend(first);
        for c in classes {
            *self.classes.entry(c.clone()).or_default() += 1;
        }
        if classes.iter().any(|c| matches_predicted(c, predicted)) {
            self.predicted += 1;
        }
    }

    /// Runs the checker actually ran on.
    pub fn ran(&self) -> u64 {
        self.runs - self.not_run
    }

    /// Detections.
    pub fn detected(&self) -> u64 {
        self.detected
    }

    /// Deterministic JSON.
    pub fn to_json(&self) -> Value {
        let ran = self.ran();
        let rate = (ran > 0).then(|| crate::enumerate_cmd::ratio(self.detected, ran));
        json!({
            "runs": self.runs, "ran": ran, "errors": self.errors, "detected": self.detected,
            "rate": rate, "median_first_ops": median_u64(&self.first_ops),
            "predicted_class_fired": self.predicted, "classes": self.classes,
        })
    }

    /// Timing JSON.
    pub fn timing_json(&self) -> Value {
        json!({"total_seconds": self.seconds.iter().sum::<f64>(),
               "median_seconds": median_f64(&self.seconds)})
    }
}

/// Tallies of the three checkers.
#[derive(Debug, Default, Clone)]
pub struct Triple {
    /// Anomaly.
    pub core: Tally,
    /// adya.
    pub adya: Tally,
    /// Elle.
    pub elle: Tally,
}

impl Triple {
    /// Add one run to all three.
    pub fn add(&mut self, o: &Outcome, predicted: &[&str]) {
        self.core.add(o, Which::Core, predicted);
        self.adya.add(o, Which::Adya, predicted);
        self.elle.add(o, Which::Elle, predicted);
    }

    /// Deterministic JSON.
    pub fn to_json(&self) -> Value {
        json!({"anomaly": self.core.to_json(), "adya": self.adya.to_json(),
               "elle": self.elle.to_json()})
    }

    /// Timing JSON.
    pub fn timing_json(&self) -> Value {
        json!({"anomaly": self.core.timing_json(), "adya": self.adya.timing_json(),
               "elle": self.elle.timing_json()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predicted_and_medians() {
        assert!(matches_predicted("G-single-realtime", &["G-single"]));
        assert!(matches_predicted(
            "G-single-realtime",
            &["G-single-realtime"]
        ));
        assert!(!matches_predicted("G-single-predicate", &["G-single"]));
        assert!(matches_predicted("G2", &["G2"]));
        assert_eq!(median_u64(&[5, 1, 9, 3]), Some(3));
        assert_eq!(median_u64(&[]), None);
        assert_eq!(median_f64(&[2.0, 1.0, 3.0]), Some(2.0));
        let t = Tally::default();
        assert_eq!(t.to_json()["rate"], Value::Null);
        assert_eq!(t.ran(), 0);
    }
}
