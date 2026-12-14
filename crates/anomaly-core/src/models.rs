//! Consistency models and the anomalies each forbids. Sources are listed
//! in `docs/theory/MODELS.md` (Adya's thesis, Elle's consistency-model graph,
//! Cerone and Gotsman for snapshot isolation).

use anomaly_history::{AnomalyClass, CycleBase, NonCycle, OrderTag};

/// Definite bugs: forbidden by every model.
const ALWAYS: &[NonCycle] = &[
    NonCycle::Internal,
    NonCycle::PredicateMismatch,
    NonCycle::AggregateMismatch,
    NonCycle::IncompatibleOrder,
    NonCycle::LifecycleViolation,
    NonCycle::DuplicateElement,
];

const G1_SINGLES: &[NonCycle] = &[NonCycle::G1a, NonCycle::G1aPredicate, NonCycle::G1b];

/// A consistency model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// Name used on the command line and in reports.
    pub name: &'static str,
    /// Position in the strength order used for "weakest model ruled out";
    /// lower is weaker. Models with equal rank are incomparable.
    pub rank: u8,
    /// Forbidden cycle classes.
    pub cycles: &'static [CycleBase],
    /// Order edges a forbidden cycle may use.
    pub orders: &'static [OrderTag],
    /// Forbidden non-cycle anomalies, in addition to `ALWAYS`.
    pub singles: &'static [NonCycle],
}

const DATA: &[OrderTag] = &[OrderTag::None];
/// ADR 0011: session guarantees relate transactions of one session only.
/// Process order is forbidden only through real-time order.
const SESSION: &[OrderTag] = &[OrderTag::None, OrderTag::Session];
const REALTIME: &[OrderTag] = &[
    OrderTag::None,
    OrderTag::Process,
    OrderTag::Session,
    OrderTag::Realtime,
];

const RC_CYCLES: &[CycleBase] = &[CycleBase::G0, CycleBase::G1c];
const RR_CYCLES: &[CycleBase] = &[
    CycleBase::G0,
    CycleBase::G1c,
    CycleBase::GSingle,
    CycleBase::GNonadjacent,
    CycleBase::G2Item,
];
const SI_CYCLES: &[CycleBase] = &[
    CycleBase::G0,
    CycleBase::G1c,
    CycleBase::GSingle,
    CycleBase::GSinglePredicate,
    CycleBase::GNonadjacent,
    CycleBase::GNonadjacentPredicate,
];
const SER_CYCLES: &[CycleBase] = &[
    CycleBase::G0,
    CycleBase::G1c,
    CycleBase::GSingle,
    CycleBase::GSinglePredicate,
    CycleBase::GNonadjacent,
    CycleBase::GNonadjacentPredicate,
    CycleBase::G2Item,
    CycleBase::G2,
];
const SI_SINGLES: &[NonCycle] = &[
    NonCycle::G1a,
    NonCycle::G1aPredicate,
    NonCycle::G1b,
    NonCycle::InternalPredicate,
];

/// The model table.
pub const MODELS: &[Model] = &[
    Model {
        name: "read-uncommitted",
        rank: 0,
        cycles: &[CycleBase::G0],
        orders: DATA,
        singles: &[],
    },
    Model {
        name: "read-committed",
        rank: 1,
        cycles: RC_CYCLES,
        orders: DATA,
        singles: G1_SINGLES,
    },
    Model {
        name: "repeatable-read",
        rank: 2,
        cycles: RR_CYCLES,
        orders: DATA,
        singles: G1_SINGLES,
    },
    Model {
        name: "snapshot-isolation",
        rank: 2,
        cycles: SI_CYCLES,
        orders: DATA,
        singles: SI_SINGLES,
    },
    Model {
        name: "serializable",
        rank: 3,
        cycles: SER_CYCLES,
        orders: DATA,
        singles: SI_SINGLES,
    },
    Model {
        name: "strong-session-snapshot-isolation",
        rank: 4,
        cycles: SI_CYCLES,
        orders: SESSION,
        singles: SI_SINGLES,
    },
    Model {
        name: "strong-session-serializable",
        rank: 4,
        cycles: SER_CYCLES,
        orders: SESSION,
        singles: SI_SINGLES,
    },
    Model {
        name: "strict-serializable",
        rank: 5,
        cycles: SER_CYCLES,
        orders: REALTIME,
        singles: SI_SINGLES,
    },
];

impl Model {
    /// Look up a model by name.
    pub fn by_name(name: &str) -> Option<&'static Model> {
        MODELS.iter().find(|m| m.name == name)
    }

    /// Whether the model forbids an anomaly of this class.
    pub fn forbids(&self, class: AnomalyClass) -> bool {
        match class {
            AnomalyClass::Cycle { base, order } => {
                self.cycles.contains(&base) && self.orders.contains(&order)
            }
            AnomalyClass::Single { which } => {
                ALWAYS.contains(&which) || self.singles.contains(&which)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cyc(base: CycleBase, order: OrderTag) -> AnomalyClass {
        AnomalyClass::Cycle { base, order }
    }

    #[test]
    fn predicate_g2_separates_rr_from_serializable() {
        let g2 = cyc(CycleBase::G2, OrderTag::None);
        assert!(!Model::by_name("repeatable-read").unwrap().forbids(g2));
        assert!(!Model::by_name("snapshot-isolation").unwrap().forbids(g2));
        assert!(Model::by_name("serializable").unwrap().forbids(g2));
    }

    #[test]
    fn realtime_only_strict() {
        let c = cyc(CycleBase::G2Item, OrderTag::Realtime);
        assert!(!Model::by_name("serializable").unwrap().forbids(c));
        assert!(Model::by_name("strict-serializable").unwrap().forbids(c));
    }

    #[test]
    fn process_order_only_strict() {
        let c = cyc(CycleBase::GSingle, OrderTag::Process);
        let ss = Model::by_name("strong-session-snapshot-isolation").unwrap();
        assert!(!ss.forbids(c));
        assert!(ss.forbids(cyc(CycleBase::GSingle, OrderTag::Session)));
        assert!(Model::by_name("strict-serializable").unwrap().forbids(c));
    }

    #[test]
    fn definite_bugs_always_forbidden() {
        let m = Model::by_name("read-uncommitted").unwrap();
        assert!(m.forbids(AnomalyClass::Single {
            which: NonCycle::PredicateMismatch
        }));
        assert!(!m.forbids(AnomalyClass::Single {
            which: NonCycle::G1a
        }));
    }
}
