//! Public checker entry point. Phase 0 stub: returns a report with no
//! anomalies and every requested model `unknown`. Replaced by the checker
//! workstream; the signature is the contract the CLI and WASM build use.

use anomaly_history::io::History;
use anomaly_history::{Counts, ModelVerdict, REPORT_VERSION, Report, Verdict};

/// Checker options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckOptions {
    /// Models to report on; empty means every model in `MODELS`.
    pub models: Vec<String>,
    /// Cycle-search budget in milliseconds of wall time; `None` is unlimited.
    /// The WASM build passes a step budget through `step_budget` instead,
    /// because it has no clock.
    pub budget_ms: Option<u64>,
    /// Cycle-search budget in search steps; `None` is unlimited.
    pub step_budget: Option<u64>,
}

/// Check a history.
pub fn check(history: &History, opts: &CheckOptions) -> Report {
    let names: Vec<String> = if opts.models.is_empty() {
        crate::MODELS.iter().map(|m| m.name.to_string()).collect()
    } else {
        opts.models.clone()
    };
    Report {
        v: REPORT_VERSION,
        models: names
            .into_iter()
            .map(|model| ModelVerdict {
                model,
                verdict: Verdict::Unknown,
                anomalies: Vec::new(),
            })
            .collect(),
        weakest_ruled_out: None,
        anomalies: Vec::new(),
        timings: Vec::new(),
        counts: Counts {
            ops: history.ops.len() as u64,
            ..Counts::default()
        },
        budget_exhausted: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::{Family, Header};

    #[test]
    fn stub_reports_unknown() {
        let h = History {
            header: Header {
                v: 1,
                workload: Family::D,
                tables: vec!["t".into()],
                indexed: vec![],
                target: "x".into(),
                seed: 0,
            },
            ops: vec![],
        };
        let r = check(&h, &CheckOptions::default());
        assert_eq!(r.models.len(), crate::MODELS.len());
        let r = check(
            &h,
            &CheckOptions {
                models: vec!["serializable".into()],
                ..CheckOptions::default()
            },
        );
        assert_eq!(r.models[0].verdict, Verdict::Unknown);
    }
}
