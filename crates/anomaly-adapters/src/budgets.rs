//! Load budgets for hosted targets, about 10% of each free allowance as
//! read in December 2026 (`docs/AUDIT_POLICY.md`). The runner enforces them
//! before every transaction and persists usage per UTC day or month.

use anomaly_target::{Budget, BudgetPeriod};

/// Every hosted run is limited to this many transactions per second.
pub const HOSTED_MAX_TPS: f64 = 5.0;

/// Cloudflare D1 through the Worker: 10,000 rows written per day,
/// cleanup deletes included, and 10,000 Worker requests per day.
pub fn d1() -> Budget {
    Budget {
        period: BudgetPeriod::Day,
        rows_written: Some(10_000),
        requests: Some(10_000),
        milli_cu_hours: None,
        egress_bytes: None,
        max_tps: HOSTED_MAX_TPS,
    }
}

/// Durable Objects through the Worker: 10,000 rows written and 10,000
/// requests per day.
pub fn durable_objects() -> Budget {
    Budget {
        period: BudgetPeriod::Day,
        rows_written: Some(10_000),
        requests: Some(10_000),
        milli_cu_hours: None,
        egress_bytes: None,
        max_tps: HOSTED_MAX_TPS,
    }
}

/// Neon: 5 CU-hours (5000 milli-CU-hours) and 200 MB egress per month.
pub fn neon() -> Budget {
    Budget {
        period: BudgetPeriod::Month,
        rows_written: None,
        requests: None,
        milli_cu_hours: Some(5_000),
        egress_bytes: Some(200_000_000),
        max_tps: HOSTED_MAX_TPS,
    }
}

/// Turso Cloud: 100,000 rows written per month.
pub fn turso_cloud() -> Budget {
    Budget {
        period: BudgetPeriod::Month,
        rows_written: Some(100_000),
        requests: None,
        milli_cu_hours: None,
        egress_bytes: None,
        max_tps: HOSTED_MAX_TPS,
    }
}

/// Rows a vendor may bill per written row. D1 counts index updates as
/// rows written and half the workload tables carry an index, so every
/// hosted target is charged two rows per write to stay conservative.
pub const ROWS_PER_WRITE: u64 = 2;

/// Compute charged for Neon, in milli-CU, for every hour of wall time a
/// run keeps the endpoint awake: the free plan's largest autoscaling size
/// (2 CU), so the estimate never undercounts.
pub const NEON_MILLI_CU: u64 = 2_000;

/// Neon keeps a compute awake this long after the last query (scale to
/// zero delay), charged once per run.
pub const NEON_IDLE_TAIL_SECS: u64 = 300;

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_target::Usage;

    #[test]
    fn budgets_are_limited() {
        for b in [d1(), durable_objects(), neon(), turso_cloud()] {
            assert!((b.max_tps - 5.0).abs() < f64::EPSILON);
            assert_eq!(b.exhausted(&Usage::default()), None);
        }
        assert_eq!(d1().period, BudgetPeriod::Day);
        assert_eq!(neon().period, BudgetPeriod::Month);
        let used = Usage {
            milli_cu_hours: 5_000,
            ..Usage::default()
        };
        assert_eq!(neon().exhausted(&used), Some("compute"));
        let rows = Usage {
            rows_written: 100_000,
            ..Usage::default()
        };
        assert_eq!(turso_cloud().exhausted(&rows), Some("rows written"));
    }
}
