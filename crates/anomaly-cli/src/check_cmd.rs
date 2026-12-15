//! `anomaly check` and `anomaly explain`.

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::{Limits, read_history};
use anomaly_history::{Report, Verdict};
use anyhow::{Context, Result, bail};
use std::fmt::Write as _;
use std::path::Path;

/// Exit status of `check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    /// Consistent with every requested model.
    Consistent = 0,
    /// Some requested model is violated.
    Anomalies = 1,
    /// Unknown for some model, or the search budget ran out.
    Unknown = 2,
}

/// Exit status for a report.
pub fn status(r: &Report) -> CheckStatus {
    if r.models.iter().any(|m| m.verdict == Verdict::Inconsistent) {
        CheckStatus::Anomalies
    } else if r.budget_exhausted || r.models.iter().any(|m| m.verdict == Verdict::Unknown) {
        CheckStatus::Unknown
    } else {
        CheckStatus::Consistent
    }
}

/// Read a file no larger than the history size cap.
pub fn read_capped(path: &Path) -> Result<String> {
    let limit = Limits::default().max_bytes;
    let meta = std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if meta.len() > limit {
        bail!("{} is larger than the {limit} byte limit", path.display());
    }
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// Check a history file and return the report. With `unbounded`, the
/// size limits for untrusted input are lifted (histories this tool wrote).
pub fn check_file(
    path: &Path,
    models: &[String],
    budget_ms: Option<u64>,
    unbounded: bool,
) -> Result<Report> {
    let h = if unbounded {
        crate::convert_cmd::load_unbounded(path)?
    } else {
        let text = read_capped(path)?;
        read_history(&text, &Limits::default())
            .with_context(|| format!("parsing {}", path.display()))?
    };
    Ok(check(
        &h,
        &CheckOptions {
            models: models.to_vec(),
            budget_ms,
            ..CheckOptions::default()
        },
    ))
}

/// Short text summary of a report.
pub fn summary(r: &Report) -> String {
    let mut s = String::new();
    for m in &r.models {
        let v = match m.verdict {
            Verdict::Consistent => "consistent",
            Verdict::Inconsistent => "inconsistent",
            Verdict::Unknown => "unknown",
        };
        let _ = writeln!(s, "{:<28} {v}", m.model);
    }
    let _ = writeln!(s, "anomalies: {}", r.anomalies.len());
    for a in &r.anomalies {
        let _ = writeln!(s, "  #{} {} ({} transactions)", a.id, a.name, a.txns.len());
    }
    if let Some(w) = &r.weakest_ruled_out {
        let _ = writeln!(s, "weakest model ruled out: {w}");
    }
    if r.budget_exhausted {
        let _ = writeln!(s, "search budget exhausted: results are incomplete");
    }
    let _ = write!(
        s,
        "operations: {}, transactions: {}",
        r.counts.ops, r.counts.txns
    );
    s
}

/// Text for `explain`: the checker's narration (`anomaly_core::narrate`),
/// then the anomaly's transactions and witness edges.
pub fn explain(report: &Report, id: u32) -> Option<String> {
    let a = report.anomalies.iter().find(|a| a.id == id)?;
    let mut s = anomaly_core::narrate(report, id).unwrap_or_default();
    if !s.is_empty() && !s.ends_with('\n') {
        s.push('\n');
    }
    let _ = writeln!(s, "anomaly #{} {}", a.id, a.name);
    if !a.detail.is_empty() {
        let _ = writeln!(s, "{}", a.detail);
    }
    for t in &a.txns {
        let _ = writeln!(
            s,
            "  T{}: process {}, session {}, invoke op {}, completion op {}",
            t.txn,
            t.process,
            t.session,
            t.invoke,
            t.complete
                .map_or_else(|| "none".to_string(), |c| c.to_string())
        );
    }
    for e in &a.edges {
        let kind = serde_json::to_string(&e.kind).unwrap_or_default();
        let source = serde_json::to_string(&e.source).unwrap_or_default();
        let _ = writeln!(
            s,
            "  T{} -> T{}  {} ({})",
            e.from,
            e.to,
            kind.trim_matches('"'),
            source.trim_matches('"')
        );
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::{Counts, ModelVerdict};

    fn report(v: Verdict) -> Report {
        Report {
            v: 1,
            models: vec![ModelVerdict {
                model: "serializable".into(),
                verdict: v,
                anomalies: vec![],
            }],
            weakest_ruled_out: Some("serializable".into()),
            anomalies: vec![],
            timings: vec![],
            counts: Counts::default(),
            budget_exhausted: false,
        }
    }

    #[test]
    fn statuses_and_text() {
        assert_eq!(
            status(&report(Verdict::Consistent)),
            CheckStatus::Consistent
        );
        assert_eq!(
            status(&report(Verdict::Inconsistent)),
            CheckStatus::Anomalies
        );
        assert_eq!(status(&report(Verdict::Unknown)), CheckStatus::Unknown);
        let mut r = report(Verdict::Consistent);
        r.budget_exhausted = true;
        assert_eq!(status(&r), CheckStatus::Unknown);
        let s = summary(&r);
        assert!(
            s.contains("serializable") && s.contains("budget exhausted") && s.contains("weakest")
        );
        assert!(explain(&r, 0).is_none());
    }
}
