//! Per-model comparison of Anomaly with adya and Elle for
//! `anomaly differential`: Elle and adya anomaly names mapped to Anomaly's,
//! counts per source and model, and a category for every disagreement
//! whose cause is recognisable.

use crate::oracles::ExtStatus;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Anomaly's verdict for one model: violated, and the classes reported
/// against it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Core {
    /// The model is violated.
    pub bad: bool,
    /// Anomaly classes counted against the model.
    pub classes: Vec<String>,
}

/// An external checker's verdict for one model.
#[derive(Debug, Clone, PartialEq)]
pub struct Other {
    /// Status.
    pub status: ExtStatus,
    /// Anomaly names, as the checker spells them.
    pub anomalies: Vec<String>,
}

/// Names that describe the analysis, not an anomaly.
fn informational(name: &str) -> bool {
    name == "empty-transaction-graph"
        || name == "cycle-search-timeout"
        || name.ends_with("-cycle-exists")
}

/// Anomaly's names for one Elle (or adya) anomaly name; empty when Anomaly
/// has no counterpart. Elle's `-process` order is Anomaly's `-session` or
/// `-process` (the projection keeps sessions as Elle processes).
pub fn map_name(name: &str) -> Vec<String> {
    if informational(name) {
        return Vec::new();
    }
    let (base, suffix) = ["-process", "-realtime"]
        .iter()
        .find_map(|s| name.strip_suffix(s).map(|b| (b, *s)))
        .unwrap_or((name, ""));
    let base = match base {
        "G-single-item" => "G-single",
        "G-nonadjacent-item" => "G-nonadjacent",
        "duplicate-elements" => "duplicate-element",
        "G0" | "G1a" | "G1b" | "G1c" | "G2-item" | "G-single" | "G-nonadjacent" | "G2"
        | "internal" | "incompatible-order" => base,
        _ => return Vec::new(),
    };
    match suffix {
        "-process" => vec![format!("{base}-session"), format!("{base}-process")],
        s => vec![format!("{base}{s}")],
    }
}

/// Mapped names of a checker's anomalies.
pub fn mapped(names: &[String]) -> BTreeSet<String> {
    names.iter().flat_map(|n| map_name(n)).collect()
}

/// How a comparison came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Same verdict.
    Agree,
    /// Only Anomaly reports the model violated.
    AnomalyOnly,
    /// Only the other checker does.
    OtherOnly,
    /// The other checker gave no verdict (its status says why).
    NoVerdict,
}

/// Compare one model.
pub fn outcome(core: &Core, other: &Other) -> Outcome {
    let bad = match other.status {
        ExtStatus::Invalid => true,
        ExtStatus::Valid => false,
        _ => return Outcome::NoVerdict,
    };
    match (core.bad, bad) {
        (true, false) => Outcome::AnomalyOnly,
        (false, true) => Outcome::OtherOnly,
        _ => Outcome::Agree,
    }
}

/// Cycle classes of the item projection that Anomaly reports as predicate
/// classes when one anti-dependency comes from an empty point read. Elle
/// also reports `lost-update` when two such reads see the initial state
/// and both transactions then append.
fn item_cycle(name: &str) -> bool {
    ["G2-item", "G-single-item", "G-nonadjacent-item"]
        .iter()
        .any(|b| name.starts_with(b))
}

/// Anomaly classes that need a predicate read (G2 is the predicate cycle
/// class; G2-item is not).
fn predicate_class(c: &str) -> bool {
    c.contains("predicate") || c == "G2" || (c.starts_with("G2-") && !c.starts_with("G2-item"))
}

/// Category of one disagreement, or `None` when the cause is not
/// recognised (classified by hand in docs/ORACLES.md, history kept).
/// `ser` is Anomaly's verdict against serializable on the same history.
pub fn category(model: &str, core: &Core, other: &Other, ser: &Core) -> Option<&'static str> {
    match outcome(core, other) {
        Outcome::Agree => None,
        Outcome::NoVerdict => Some(match other.status {
            ExtStatus::Timeout => "finding: timeout",
            ExtStatus::OutOfMemory => "finding: out of memory",
            ExtStatus::Unknown if other.anomalies.iter().any(|a| a == "cycle-search-timeout") => {
                "elle-behaviour: cycle search timed out"
            }
            ExtStatus::Unknown => "elle-behaviour: unknown",
            ExtStatus::NotRun => "not run",
            _ => "finding: checker error",
        }),
        Outcome::OtherOnly => {
            let real: Vec<&String> = other
                .anomalies
                .iter()
                .filter(|a| !informational(a))
                .collect();
            let empty_read = model == "repeatable-read"
                && real.iter().any(|a| item_cycle(a))
                && real.iter().all(|a| item_cycle(a) || *a == "lost-update")
                && ser.bad
                && ser.classes.iter().any(|c| predicate_class(c));
            empty_read.then_some("model-mapping: empty point read (ADR 0011)")
        }
        Outcome::AnomalyOnly => (!core.classes.is_empty()
            && core.classes.iter().all(|c| predicate_class(c)))
        .then_some("out-of-scope: predicate anomaly"),
    }
}

/// Counts for one checker in one (source, model) cell.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    /// Same verdict.
    pub agree: u64,
    /// Only Anomaly says violated.
    pub anomaly_only: u64,
    /// Only the other checker says violated.
    pub other_only: u64,
    /// The other checker said unknown.
    pub unknown: u64,
    /// The other checker timed out.
    pub timeout: u64,
    /// The other checker ran out of memory.
    pub out_of_memory: u64,
    /// The other checker failed.
    pub error: u64,
    /// The other checker was not run (not installed, or skipped).
    pub not_run: u64,
    /// Both say violated and share a mapped anomaly class.
    pub classes_shared: u64,
    /// Both say violated and share no mapped class.
    pub classes_disjoint: u64,
}

impl Tally {
    /// Add one comparison.
    pub fn add(&mut self, core: &Core, other: &Other) {
        match outcome(core, other) {
            Outcome::Agree => {
                self.agree += 1;
                if core.bad {
                    let ours: BTreeSet<&String> = core.classes.iter().collect();
                    if mapped(&other.anomalies).iter().any(|n| ours.contains(n)) {
                        self.classes_shared += 1;
                    } else {
                        self.classes_disjoint += 1;
                    }
                }
            }
            Outcome::AnomalyOnly => self.anomaly_only += 1,
            Outcome::OtherOnly => self.other_only += 1,
            Outcome::NoVerdict => match other.status {
                ExtStatus::Unknown => self.unknown += 1,
                ExtStatus::Timeout => self.timeout += 1,
                ExtStatus::OutOfMemory => self.out_of_memory += 1,
                ExtStatus::NotRun => self.not_run += 1,
                _ => self.error += 1,
            },
        }
    }

    /// Evidence JSON.
    pub fn to_json(self) -> Value {
        json!({"agree": self.agree, "anomaly_only": self.anomaly_only,
               "other_only": self.other_only, "unknown": self.unknown,
               "timeout": self.timeout, "out_of_memory": self.out_of_memory,
               "error": self.error, "not_run": self.not_run,
               "classes_shared": self.classes_shared,
               "classes_disjoint": self.classes_disjoint})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn other(status: ExtStatus, names: &[&str]) -> Other {
        Other {
            status,
            anomalies: names.iter().map(ToString::to_string).collect(),
        }
    }

    fn core(bad: bool, classes: &[&str]) -> Core {
        Core {
            bad,
            classes: classes.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn maps_names() {
        assert_eq!(map_name("G-single-item"), vec!["G-single"]);
        assert_eq!(
            map_name("G-single-item-process"),
            vec!["G-single-session", "G-single-process"]
        );
        assert_eq!(map_name("G2-item-realtime"), vec!["G2-item-realtime"]);
        assert_eq!(map_name("duplicate-elements"), vec!["duplicate-element"]);
        assert_eq!(map_name("lost-update"), Vec::<String>::new());
        assert_eq!(map_name("strong-PL-1-cycle-exists"), Vec::<String>::new());
        assert_eq!(map_name("empty-transaction-graph"), Vec::<String>::new());
        assert_eq!(map_name("G1c"), vec!["G1c"]);
    }

    #[test]
    fn outcomes_and_categories() {
        let ok = core(false, &[]);
        let ser = core(true, &["G2"]);
        let g2 = other(ExtStatus::Invalid, &["G2-item"]);
        assert_eq!(outcome(&ok, &g2), Outcome::OtherOnly);
        assert_eq!(
            category("repeatable-read", &ok, &g2, &ser),
            Some("model-mapping: empty point read (ADR 0011)")
        );
        assert_eq!(category("serializable", &ok, &g2, &ser), None);
        let lu = other(ExtStatus::Invalid, &["G-single-item", "lost-update"]);
        assert_eq!(
            category(
                "repeatable-read",
                &ok,
                &lu,
                &core(true, &["G-single-predicate"])
            ),
            Some("model-mapping: empty point read (ADR 0011)")
        );
        let only_lu = other(ExtStatus::Invalid, &["lost-update"]);
        assert_eq!(category("repeatable-read", &ok, &only_lu, &ser), None);
        assert_eq!(
            category("repeatable-read", &ok, &g2, &core(true, &["G2-item"])),
            None
        );
        let pred = core(true, &["G-single-predicate"]);
        assert_eq!(
            category(
                "snapshot-isolation",
                &pred,
                &other(ExtStatus::Valid, &[]),
                &ser
            ),
            Some("out-of-scope: predicate anomaly")
        );
        assert_eq!(
            category(
                "serializable",
                &core(true, &["G1c"]),
                &other(ExtStatus::Valid, &[]),
                &ser
            ),
            None
        );
        for (st, names, want) in [
            (ExtStatus::Timeout, vec![], "finding: timeout"),
            (ExtStatus::OutOfMemory, vec![], "finding: out of memory"),
            (
                ExtStatus::Unknown,
                vec!["cycle-search-timeout"],
                "elle-behaviour: cycle search timed out",
            ),
            (ExtStatus::Unknown, vec![], "elle-behaviour: unknown"),
            (ExtStatus::NotRun, vec![], "not run"),
            (ExtStatus::Error, vec![], "finding: checker error"),
        ] {
            assert_eq!(
                category("serializable", &ok, &other(st, &names), &ser),
                Some(want)
            );
        }
        assert_eq!(
            category("serializable", &ok, &other(ExtStatus::Valid, &[]), &ser),
            None
        );
    }

    #[test]
    fn tallies() {
        let mut t = Tally::default();
        t.add(
            &core(true, &["G-single"]),
            &other(ExtStatus::Invalid, &["G-single-item"]),
        );
        t.add(
            &core(true, &["G2"]),
            &other(ExtStatus::Invalid, &["G2-item"]),
        );
        t.add(&core(false, &[]), &other(ExtStatus::Valid, &[]));
        t.add(&core(true, &[]), &other(ExtStatus::Valid, &[]));
        t.add(&core(false, &[]), &other(ExtStatus::Invalid, &[]));
        for s in [
            ExtStatus::Unknown,
            ExtStatus::Timeout,
            ExtStatus::OutOfMemory,
            ExtStatus::Error,
            ExtStatus::NotRun,
        ] {
            t.add(&core(false, &[]), &other(s, &[]));
        }
        assert_eq!((t.agree, t.classes_shared, t.classes_disjoint), (3, 1, 1));
        assert_eq!((t.anomaly_only, t.other_only), (1, 1));
        assert_eq!(
            (t.unknown, t.timeout, t.out_of_memory, t.error, t.not_run),
            (1, 1, 1, 1, 1)
        );
        assert_eq!(t.to_json()["agree"], 3);
    }
}
