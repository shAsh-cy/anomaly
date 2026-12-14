//! Cycle classification (SPEC section 5).
//!
//! Order edges count as neither `wr` nor `rw`. With only `ww` data edges a
//! cycle is `G0`; with `ww` and `wr` (at least one `wr`) it is `G1c`; with
//! exactly one `rw` it is `G-single` or `G-single-predicate` by that edge's
//! tag; with two or more `rw`, none adjacent (cyclically), it is
//! `G-nonadjacent` (all item-tagged) or `G-nonadjacent-predicate`; otherwise `G2-item` when every `rw` is item-tagged and
//! `G2` when any is predicate-tagged. The order tag is the strongest order
//! edge used; process and session
//! order together count as real-time order (ADR 0011).

use crate::edges::Label;
use anomaly_history::{CycleBase, OrderTag};

/// Classify a cycle given its edge labels in cycle order. `None` when the
/// cycle has no data edge.
pub(crate) fn classify(labels: &[Label]) -> Option<(CycleBase, OrderTag)> {
    if !labels.iter().any(|l| !l.is_order()) {
        return None;
    }
    let has = |x: Label| labels.contains(&x);
    // Process and session order are incomparable (ADR 0011); a cycle that
    // needs both is ordered only by real time, which contains both.
    let order = if has(Label::Realtime) || (has(Label::Process) && has(Label::Session)) {
        OrderTag::Realtime
    } else if has(Label::Session) {
        OrderTag::Session
    } else if has(Label::Process) {
        OrderTag::Process
    } else {
        OrderTag::None
    };
    let rws: Vec<Label> = labels.iter().copied().filter(|l| l.is_rw()).collect();
    let base = match rws.as_slice() {
        [] if labels.contains(&Label::Wr) => CycleBase::G1c,
        [] => CycleBase::G0,
        [Label::RwPred] => CycleBase::GSinglePredicate,
        [_] => CycleBase::GSingle,
        _ => {
            let n = labels.len();
            let adjacent = (0..n).any(|i| labels[i].is_rw() && labels[(i + 1) % n].is_rw());
            if !adjacent && rws.contains(&Label::RwPred) {
                CycleBase::GNonadjacentPredicate
            } else if !adjacent {
                CycleBase::GNonadjacent
            } else if rws.contains(&Label::RwPred) {
                CycleBase::G2
            } else {
                CycleBase::G2Item
            }
        }
    };
    Some((base, order))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Label::*;

    #[test]
    fn classes() {
        let c = |l: &[Label]| classify(l).map(|x| x.0);
        assert_eq!(c(&[Ww, Ww]), Some(CycleBase::G0));
        assert_eq!(c(&[Ww, Wr]), Some(CycleBase::G1c));
        assert_eq!(c(&[RwItem, Wr]), Some(CycleBase::GSingle));
        assert_eq!(c(&[RwPred, Ww]), Some(CycleBase::GSinglePredicate));
        assert_eq!(
            c(&[RwItem, Wr, RwPred, Ww]),
            Some(CycleBase::GNonadjacentPredicate)
        );
        assert_eq!(c(&[RwItem, Wr, RwItem, Ww]), Some(CycleBase::GNonadjacent));
        assert_eq!(c(&[RwItem, RwItem]), Some(CycleBase::G2Item));
        assert_eq!(c(&[RwPred, RwPred]), Some(CycleBase::G2));
        assert_eq!(c(&[RwItem, Wr, RwItem]), Some(CycleBase::G2Item));
        assert_eq!(c(&[Realtime, Process]), None);
        assert_eq!(
            classify(&[Ww, Process, Realtime]),
            Some((CycleBase::G0, OrderTag::Realtime))
        );
        assert_eq!(
            classify(&[RwItem, Session, Process]),
            Some((CycleBase::GSingle, OrderTag::Realtime))
        );
        assert_eq!(
            classify(&[RwItem, Session]),
            Some((CycleBase::GSingle, OrderTag::Session))
        );
    }
}
