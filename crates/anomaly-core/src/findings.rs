//! Non-cycle anomalies found while building the graph.

use anomaly_history::NonCycle;

/// A non-cycle anomaly before ids are assigned.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Finding {
    /// Which anomaly.
    pub(crate) which: NonCycle,
    /// Transactions involved, by index.
    pub(crate) txns: Vec<u32>,
    /// Plain-text explanation.
    pub(crate) detail: String,
}

/// Collected findings.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    pub(crate) list: Vec<Finding>,
}

impl Findings {
    pub(crate) fn add(&mut self, which: NonCycle, txns: Vec<u32>, detail: String) {
        self.list.push(Finding {
            which,
            txns,
            detail,
        });
    }

    /// Sort and remove exact duplicates, for deterministic ids.
    pub(crate) fn finish(&mut self) {
        self.list.sort();
        self.list.dedup();
    }
}
