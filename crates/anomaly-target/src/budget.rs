//! Load budgets for hosted targets (BUILD section 6.3).

use serde::{Deserialize, Serialize};

/// Period a budget resets over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BudgetPeriod {
    /// Calendar day, UTC.
    Day,
    /// Calendar month, UTC.
    Month,
}

/// Limits for one target and period. `None` means not limited on that axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Budget {
    /// Reset period.
    pub period: BudgetPeriod,
    /// Rows written, including cleanup deletes.
    pub rows_written: Option<u64>,
    /// Requests.
    pub requests: Option<u64>,
    /// Compute, in milli-CU-hours.
    pub milli_cu_hours: Option<u64>,
    /// Egress bytes.
    pub egress_bytes: Option<u64>,
    /// Maximum transactions per second per run.
    pub max_tps: f64,
}

/// Consumption so far in the current period.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Rows written.
    pub rows_written: u64,
    /// Requests.
    pub requests: u64,
    /// Compute, in milli-CU-hours.
    pub milli_cu_hours: u64,
    /// Egress bytes.
    pub egress_bytes: u64,
}

impl Budget {
    /// The first axis on which `used` has reached the limit, if any.
    pub fn exhausted(&self, used: &Usage) -> Option<&'static str> {
        let over = |lim: Option<u64>, v: u64| lim.is_some_and(|l| v >= l);
        if over(self.rows_written, used.rows_written) {
            Some("rows written")
        } else if over(self.requests, used.requests) {
            Some("requests")
        } else if over(self.milli_cu_hours, used.milli_cu_hours) {
            Some("compute")
        } else if over(self.egress_bytes, used.egress_bytes) {
            Some("egress")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhaustion() {
        let b = Budget {
            period: BudgetPeriod::Day,
            rows_written: Some(10),
            requests: None,
            milli_cu_hours: None,
            egress_bytes: None,
            max_tps: 5.0,
        };
        let mut u = Usage::default();
        assert_eq!(b.exhausted(&u), None);
        u.rows_written = 10;
        assert_eq!(b.exhausted(&u), Some("rows written"));
    }
}
