//! Property tests over seeded random histories.
#![allow(clippy::unwrap_used)]

mod common;

use anomaly_core::testing::edges;
use anomaly_history::{
    AnomalyClass, CycleBase, EdgeKind, EdgeSource, OrderTag, Report, RuleId, Verdict, WitnessEdge,
};
use common::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

fn inconsistent(r: &Report) -> BTreeSet<String> {
    r.models
        .iter()
        .filter(|m| m.verdict == Verdict::Inconsistent)
        .map(|m| m.model.clone())
        .collect()
}

/// Independent classifier over (kind, source) pairs.
fn classify(es: &[(EdgeKind, EdgeSource)]) -> Option<(CycleBase, OrderTag)> {
    let is_rw = |e: &(EdgeKind, EdgeSource)| e.0 == EdgeKind::Rw;
    let order = es.iter().fold(OrderTag::None, |o, e| {
        o.max(match e.0 {
            EdgeKind::Process => OrderTag::Process,
            EdgeKind::Session => OrderTag::Session,
            EdgeKind::Realtime => OrderTag::Realtime,
            _ => OrderTag::None,
        })
    });
    if es.iter().all(|e| e.1 == EdgeSource::Order) {
        return None;
    }
    let rws: Vec<_> = es.iter().filter(|e| is_rw(e)).collect();
    let n = es.len();
    let base = match rws.len() {
        0 if es.iter().any(|e| e.0 == EdgeKind::Wr) => CycleBase::G1c,
        0 => CycleBase::G0,
        1 if rws[0].1 == EdgeSource::Predicate => CycleBase::GSinglePredicate,
        1 => CycleBase::GSingle,
        _ if !(0..n).any(|i| is_rw(&es[i]) && is_rw(&es[(i + 1) % n])) => {
            if rws.iter().any(|e| e.1 == EdgeSource::Predicate) {
                CycleBase::GNonadjacentPredicate
            } else {
                CycleBase::GNonadjacent
            }
        }
        _ if rws.iter().any(|e| e.1 == EdgeSource::Predicate) => CycleBase::G2,
        _ => CycleBase::G2Item,
    };
    Some((base, order))
}

fn order_of(k: EdgeKind) -> OrderTag {
    match k {
        EdgeKind::Process => OrderTag::Process,
        EdgeKind::Session => OrderTag::Session,
        EdgeKind::Realtime => OrderTag::Realtime,
        _ => OrderTag::None,
    }
}

/// Every simple cycle on node sets smaller than `nodes`, as label lists.
fn sub_cycles(
    nodes: &[u32],
    es: &[(u32, u32, EdgeKind, EdgeSource)],
) -> Vec<Vec<(EdgeKind, EdgeSource)>> {
    let mut out = Vec::new();
    let k = nodes.len();
    for &start in nodes {
        // (node, path labels, visited nodes)
        let mut stack = vec![(start, Vec::new(), vec![start])];
        while let Some((v, path, seen)) = stack.pop() {
            for e in es.iter().filter(|e| e.0 == v) {
                let mut p = path.clone();
                p.push((e.2, e.3));
                if e.1 == start {
                    if seen.len() < k {
                        out.push(p);
                    }
                } else if e.1 > start && !seen.contains(&e.1) && seen.len() + 1 < k {
                    let mut sn = seen.clone();
                    sn.push(e.1);
                    stack.push((e.1, p, sn));
                }
            }
        }
    }
    out
}

fn check_proof(e: &WitnessEdge) {
    let j = &e.proof;
    if e.source == EdgeSource::Order {
        assert!(j.row.is_none() && !j.ops.is_empty(), "{e:?}");
        return;
    }
    assert!(
        j.tbl.is_some() && j.row.is_some() && !j.versions.is_empty(),
        "{e:?}"
    );
    assert!(!j.ops.is_empty(), "{e:?}");
    let writer = |i: u32| j.versions.get(i as usize).and_then(|v| v.writer);
    // The successor is the first later version its writer installed.
    let later = |i: u32, t: u32| {
        j.versions
            .iter()
            .skip(i as usize + 1)
            .any(|v| v.writer == Some(t))
    };
    match j.rule {
        RuleId::ItemWw => {
            let o = j.observed.unwrap();
            assert_eq!(writer(o), Some(e.from), "{e:?}");
            assert!(later(o, e.to), "{e:?}");
        }
        RuleId::ItemWr | RuleId::H7 => assert_eq!(writer(j.observed.unwrap()), Some(e.from)),
        RuleId::H1 if e.kind == EdgeKind::Wr => {
            assert!(j.pred.is_some());
            assert_eq!(writer(j.observed.unwrap()), Some(e.from));
        }
        RuleId::ItemRw | RuleId::H1 => {
            assert!(later(j.observed.unwrap(), e.to), "{e:?}");
        }
        RuleId::H4Hi | RuleId::H4Lo | RuleId::H6 => {
            assert!(j.pred.is_some(), "{e:?}");
            let (lo, hi) = j.candidates.unwrap();
            if e.kind == EdgeKind::Rw {
                assert!(later(hi, e.to), "{e:?}");
                for i in lo..=hi {
                    let sat = j.versions[i as usize].sat;
                    if j.rule == RuleId::H6 && lo > 0 {
                        assert_ne!(sat, Some(false), "{e:?}");
                    } else {
                        assert_ne!(sat, Some(true), "{e:?}");
                    }
                }
            } else {
                assert_eq!(writer(lo), Some(e.from), "{e:?}");
            }
        }
        RuleId::Realtime | RuleId::Process | RuleId::Session => panic!("{e:?}"),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// A serial execution is consistent with every model: no false positive.
    #[test]
    fn serial_histories_are_consistent(seed in any::<u64>(), n in 1usize..80) {
        let h = random_history(seed, n, false, seed % 2 == 0);
        let r = run(&h);
        prop_assert!(r.anomalies.is_empty(), "{:?}", names(&r));
        prop_assert!(r.models.iter().all(|m| m.verdict == Verdict::Consistent));
    }

    #[test]
    fn deterministic_and_proofs_complete(seed in any::<u64>()) {
        let h = random_history(seed, 30, true, false);
        let a = run(&h);
        let b = run(&h);
        prop_assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
        for an in &a.anomalies {
            for e in &an.edges {
                check_proof(e);
            }
            prop_assert!(anomaly_core::narrate(&a, an.id).is_some());
        }
    }

    #[test]
    fn witnesses_are_minimal_simple_cycles(seed in any::<u64>()) {
        let h = random_history(seed, 30, true, false);
        let r = run(&h);
        let all = edges(&h);
        for an in &r.anomalies {
            let AnomalyClass::Cycle { base, order } = an.class else { continue };
            let n = an.edges.len();
            let nodes: BTreeSet<u32> = an.edges.iter().map(|e| e.from).collect();
            prop_assert_eq!(nodes.len(), n, "not simple");
            for i in 0..n {
                prop_assert_eq!(an.edges[i].to, an.edges[(i + 1) % n].from);
            }
            let labels: Vec<_> = an.edges.iter().map(|e| (e.kind, e.source)).collect();
            prop_assert_eq!(classify(&labels), Some((base, order)));
            let nodes: Vec<u32> = nodes.into_iter().collect();
            if nodes.len() > 7 {
                continue;
            }
            let es: Vec<_> = all
                .iter()
                .copied()
                .filter(|e| nodes.contains(&e.0) && nodes.contains(&e.1) && order_of(e.2) <= order)
                .collect();
            for c in sub_cycles(&nodes, &es) {
                prop_assert_ne!(classify(&c).map(|x| x.0), Some(base), "{} has a smaller {:?}", an.name, c);
            }
        }
    }

    /// Observing the final state adds edges and never removes a verdict.
    #[test]
    fn more_observations_keep_verdicts(seed in any::<u64>()) {
        let a = run(&random_history(seed, 30, true, false));
        let b = run(&random_history(seed, 30, true, true));
        let (ia, ib) = (inconsistent(&a), inconsistent(&b));
        prop_assert!(ia.is_subset(&ib), "{:?} vs {:?}: {:?} / {:?}", ia, ib, names(&a), names(&b));
    }
}
