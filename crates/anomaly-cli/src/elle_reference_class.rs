//! Categories for disagreements between Anomaly and elle-cli's expected
//! results on elle-cli's own test histories (`anomaly elle-reference`).
//! Recognisable causes are classified automatically; the rest by hand
//! in [`HAND`], with the reason.

use crate::elle_reference::{Side, verdict_label};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Category labels.
pub const AGREE: &str = "agree";
/// Anomaly's importer skipped operations of the file (a guard: it reads
/// every list-append operation since operations without `:f` count as
/// transactions).
pub const IMPORTER: &str = "anomaly-bug: importer skipped operations";
/// Elle returns `unknown`.
pub const ELLE_UNKNOWN: &str = "elle-behaviour: unknown on an empty transaction graph";
/// Elle places every committed append in the list; Anomaly imports an
/// append as `ap`, an update that may have found no row (SPEC section 3,
/// ADR 0010), so an append no read observes has no known position. A
/// known completeness gap of Anomaly, not a soundness problem.
pub const UNOBSERVED: &str = "Anomaly completeness: unobserved append position (ADR 0010)";
/// Anomaly misses a read of the transaction's own later append (a
/// completeness bug, forwarded to the checker's owner).
pub const FUTURE_READ: &str = "anomaly-bug (completeness): read of own later append not reported";
/// Not yet explained.
pub const UNCLASSIFIED: &str = "unclassified";

/// Disagreements classified by hand: case, category, reason.
pub const HAND: [(&str, &str, &str); 9] = [
    (
        "paper-example",
        UNOBSERVED,
        "Elle's G-single-item cycle orders [:append 256 3] (index 7) after 4; no read observes 3",
    ),
    (
        "list-append-gh-30",
        UNOBSERVED,
        "write skew through empty reads of keys 3 and 4; no read observes any append",
    ),
    (
        "list-append-anomaly-g-single-item",
        UNOBSERVED,
        "the anti-dependency targets [:append 2 1], which no read observes",
    ),
    (
        "list-append-anomaly-g2-item",
        UNOBSERVED,
        "no read observes either append; with a final read of both keys Anomaly reports serializable violated",
    ),
    (
        "list-append-anomaly-lost-update",
        UNOBSERVED,
        "the two conflicting appends 1 and 2 are never read",
    ),
    (
        "list-append-model-snapshot-isolation",
        UNOBSERVED,
        "the same history as paper-example (JSON); [:append 256 3] is never read",
    ),
    (
        "list-append-anomaly-g1b-intermediate-read",
        UNOBSERVED,
        "Elle reports G-single-item-realtime: the read of [1] after [:append 1 2] completed; append 2 is never read",
    ),
    (
        "list-append-internal-unknown-prefix",
        UNOBSERVED,
        "the transaction appends 2 then reads [1]; append 2 is never read, so Anomaly allows that it found no row",
    ),
    (
        "list-append-anomaly-future-read",
        FUTURE_READ,
        "the transaction reads [1] before its own [:append 1 1]; Anomaly reports nothing, even when another transaction also reads [1]",
    ),
];

/// Category and note for one case, judged on `side`. An import that
/// skipped operations is classified as such first.
pub fn classify(case: &str, want: &str, side: &Side) -> (&'static str, String) {
    if verdict_label(side.verdict) == want {
        return (AGREE, String::new());
    }
    if want == "unknown" {
        return (
            ELLE_UNKNOWN,
            "elle-cli expects :unknown (empty-transaction-graph: no dependency edges)".into(),
        );
    }
    if side.imported_ops < side.file_ops {
        return (
            IMPORTER,
            format!(
                "imported {} of {} operations",
                side.imported_ops, side.file_ops
            ),
        );
    }
    if let Some((_, cat, why)) = HAND.iter().find(|(c, _, _)| *c == case) {
        return (cat, (*why).to_string());
    }
    (UNCLASSIFIED, String::new())
}

/// Counts over all cases.
pub fn summary(cases: &[Value]) -> Value {
    let mut by_cat: BTreeMap<String, u64> = BTreeMap::new();
    let (mut agree, mut pm, mut pm_agree) = (0, 0, 0);
    let (mut pinned_match, mut dense_match) = (0, 0);
    for c in cases {
        *by_cat
            .entry(c["category"].as_str().unwrap_or("").to_string())
            .or_default() += 1;
        agree += u64::from(c["agree"] == true);
        pinned_match += u64::from(pinned_matches(c, "elle_pinned"));
        dense_match += u64::from(pinned_matches(c, "elle_pinned_without_index"));
        for m in c["per_model"].as_array().into_iter().flatten() {
            pm += 1;
            pm_agree += u64::from(m["agree"] == true);
        }
    }
    json!({"cases": cases.len(), "agree": agree,
           "elle_pinned_reproduces_expected": pinned_match,
           "elle_pinned_without_index_reproduces_expected": dense_match,
           "per_model_comparisons": pm, "per_model_agree": pm_agree,
           "by_category": by_cat})
}

/// The pinned elle-cli (run `key`) gives the verdict the suite expects.
fn pinned_matches(c: &Value, key: &str) -> bool {
    c[key]["status"] == c["expected"]["valid"]
}
