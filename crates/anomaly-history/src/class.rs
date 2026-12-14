//! Anomaly taxonomy (SPEC section 3.5).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

/// Cycle classes, following Elle's naming plus predicate-inclusive classes.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
pub enum CycleBase {
    /// Write cycle: only `ww` edges.
    #[serde(rename = "G0")]
    G0,
    /// Circular information flow: `ww` and `wr` edges, at least one `wr`.
    #[serde(rename = "G1c")]
    G1c,
    /// Exactly one item anti-dependency.
    #[serde(rename = "G-single")]
    GSingle,
    /// Exactly one anti-dependency, predicate-tagged.
    #[serde(rename = "G-single-predicate")]
    GSinglePredicate,
    /// Two or more anti-dependencies, none adjacent, all item-tagged.
    #[serde(rename = "G-nonadjacent")]
    GNonadjacent,
    /// Two or more anti-dependencies, none adjacent, at least one predicate-tagged.
    #[serde(rename = "G-nonadjacent-predicate")]
    GNonadjacentPredicate,
    /// Anti-dependencies, all item-tagged.
    #[serde(rename = "G2-item")]
    G2Item,
    /// Anti-dependencies, at least one predicate-tagged.
    #[serde(rename = "G2")]
    G2,
}

/// Which extra order edges a cycle needed, if any.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "lowercase")]
pub enum OrderTag {
    /// Data dependencies only.
    None,
    /// Uses per-process order.
    Process,
    /// Uses per-session order.
    Session,
    /// Uses real-time order.
    Realtime,
}

/// Anomalies that are not cycles.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum NonCycle {
    /// Aborted read of an item.
    #[serde(rename = "G1a")]
    G1a,
    /// Aborted read through a predicate.
    #[serde(rename = "G1a-predicate")]
    G1aPredicate,
    /// Intermediate read.
    #[serde(rename = "G1b")]
    G1b,
    /// A read inconsistent with the transaction's own prior operations.
    Internal,
    /// A predicate read or aggregate inconsistent with another in the same transaction.
    InternalPredicate,
    /// A returned row does not satisfy the predicate or has the wrong `attr`.
    PredicateMismatch,
    /// An aggregate that no set of candidate rows can produce.
    AggregateMismatch,
    /// Traces of one row that are not prefixes of one another.
    IncompatibleOrder,
    /// Token after a tombstone, or a trace not starting with the insert token.
    LifecycleViolation,
    /// A token appears twice in one trace, or two live rows share an id.
    DuplicateElement,
}

/// A reported anomaly class.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AnomalyClass {
    /// A dependency cycle.
    Cycle {
        /// Data-dependency class.
        base: CycleBase,
        /// Order edges used.
        order: OrderTag,
    },
    /// A non-cycle anomaly.
    Single {
        /// Which one.
        which: NonCycle,
    },
}

impl fmt::Display for CycleBase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CycleBase::G0 => "G0",
            CycleBase::G1c => "G1c",
            CycleBase::GSingle => "G-single",
            CycleBase::GSinglePredicate => "G-single-predicate",
            CycleBase::GNonadjacent => "G-nonadjacent",
            CycleBase::GNonadjacentPredicate => "G-nonadjacent-predicate",
            CycleBase::G2Item => "G2-item",
            CycleBase::G2 => "G2",
        })
    }
}

impl fmt::Display for NonCycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NonCycle::G1a => "G1a",
            NonCycle::G1aPredicate => "G1a-predicate",
            NonCycle::G1b => "G1b",
            NonCycle::Internal => "internal",
            NonCycle::InternalPredicate => "internal-predicate",
            NonCycle::PredicateMismatch => "predicate-mismatch",
            NonCycle::AggregateMismatch => "aggregate-mismatch",
            NonCycle::IncompatibleOrder => "incompatible-order",
            NonCycle::LifecycleViolation => "lifecycle-violation",
            NonCycle::DuplicateElement => "duplicate-element",
        })
    }
}

impl fmt::Display for AnomalyClass {
    /// Elle-style name, for example `G-single-realtime`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnomalyClass::Cycle { base, order } => match order {
                OrderTag::None => write!(f, "{base}"),
                OrderTag::Process => write!(f, "{base}-process"),
                OrderTag::Session => write!(f, "{base}-session"),
                OrderTag::Realtime => write!(f, "{base}-realtime"),
            },
            AnomalyClass::Single { which } => write!(f, "{which}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let c = AnomalyClass::Cycle {
            base: CycleBase::GSingle,
            order: OrderTag::Realtime,
        };
        assert_eq!(c.to_string(), "G-single-realtime");
        let c = AnomalyClass::Cycle {
            base: CycleBase::G2,
            order: OrderTag::None,
        };
        assert_eq!(c.to_string(), "G2");
        let s = AnomalyClass::Single {
            which: NonCycle::G1aPredicate,
        };
        assert_eq!(s.to_string(), "G1a-predicate");
        assert_eq!(
            NonCycle::InternalPredicate.to_string(),
            "internal-predicate"
        );
    }

    #[test]
    fn serde_round_trip() {
        let c = AnomalyClass::Cycle {
            base: CycleBase::G2Item,
            order: OrderTag::None,
        };
        let s = serde_json::to_string(&c).unwrap();
        assert_eq!(s, r#"{"kind":"cycle","base":"G2-item","order":"none"}"#);
        assert_eq!(serde_json::from_str::<AnomalyClass>(&s).unwrap(), c);
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn every_name_is_distinct() {
        let bases = [
            CycleBase::G0,
            CycleBase::G1c,
            CycleBase::GSingle,
            CycleBase::GSinglePredicate,
            CycleBase::GNonadjacent,
            CycleBase::GNonadjacentPredicate,
            CycleBase::G2Item,
            CycleBase::G2,
        ];
        let singles = [
            NonCycle::G1a,
            NonCycle::G1aPredicate,
            NonCycle::G1b,
            NonCycle::Internal,
            NonCycle::InternalPredicate,
            NonCycle::PredicateMismatch,
            NonCycle::AggregateMismatch,
            NonCycle::IncompatibleOrder,
            NonCycle::LifecycleViolation,
            NonCycle::DuplicateElement,
        ];
        let mut names: Vec<String> = Vec::new();
        for b in bases {
            for o in [
                OrderTag::None,
                OrderTag::Process,
                OrderTag::Session,
                OrderTag::Realtime,
            ] {
                names.push(AnomalyClass::Cycle { base: b, order: o }.to_string());
            }
        }
        for s in singles {
            let n = AnomalyClass::Single { which: s }.to_string();
            let wire = serde_json::to_value(s).unwrap();
            assert_eq!(wire, serde_json::Value::String(n.clone()));
            names.push(n);
        }
        let len = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), len);
    }
}
