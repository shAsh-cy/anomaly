//! Report assembly: anomaly ids, per-model verdicts and the weakest model
//! ruled out.

use crate::ctx::Ctx;
use crate::models::{MODELS, Model};
use crate::proof::witness_edge;
use crate::witness::Found;
use anomaly_history::{
    Anomaly, AnomalyClass, CycleBase, ModelVerdict, OrderTag, TxnRef, Verdict, WitnessEdge,
};

/// Anomalies in id order: non-cycle anomalies first (sorted), then cycles
/// sorted by class and transactions. Ids are positions.
pub(crate) fn anomalies(c: &Ctx<'_>, found: &Found) -> Vec<Anomaly> {
    let tref = |t: u32| -> TxnRef {
        c.txns
            .get(t as usize)
            .map_or_else(|| empty_ref(t), |x| x.txn_ref(t, c.ops))
    };
    let mut out = Vec::new();
    for f in &c.f.list {
        let class = AnomalyClass::Single { which: f.which };
        out.push(Anomaly {
            id: 0,
            class,
            name: class.to_string(),
            txns: f.txns.iter().map(|&t| tref(t)).collect(),
            edges: Vec::new(),
            detail: f.detail.clone(),
        });
    }
    let mut cycles: Vec<Anomaly> = found
        .witnesses
        .iter()
        .map(|w| {
            let class = AnomalyClass::Cycle {
                base: w.base,
                order: w.order,
            };
            let edges: Vec<WitnessEdge> = w
                .edges
                .iter()
                .filter_map(|&e| c.e.list.get(e as usize))
                .map(|e| witness_edge(c, e))
                .collect();
            Anomaly {
                id: 0,
                class,
                name: class.to_string(),
                txns: edges.iter().map(|e| tref(e.from)).collect(),
                edges,
                detail: String::new(),
            }
        })
        .collect();
    cycles.sort_by(|a, b| {
        let key = |x: &Anomaly| (x.class, x.txns.iter().map(|t| t.txn).collect::<Vec<_>>());
        key(a).cmp(&key(b))
    });
    out.extend(cycles);
    for (i, a) in out.iter_mut().enumerate() {
        a.id = u32::try_from(i).unwrap_or(u32::MAX);
    }
    out
}

fn empty_ref(t: u32) -> TxnRef {
    TxnRef {
        txn: t,
        process: 0,
        session: 0,
        invoke: 0,
        complete: None,
    }
}

/// Verdicts for the requested models (every model when empty).
pub(crate) fn verdicts(
    requested: &[String],
    anomalies: &[Anomaly],
    incomplete: &[(CycleBase, OrderTag)],
) -> Vec<ModelVerdict> {
    let names: Vec<String> = if requested.is_empty() {
        MODELS.iter().map(|m| m.name.to_string()).collect()
    } else {
        requested.to_vec()
    };
    names
        .into_iter()
        .map(|name| {
            let Some(m) = Model::by_name(&name) else {
                return ModelVerdict {
                    model: name,
                    verdict: Verdict::Unknown,
                    anomalies: Vec::new(),
                };
            };
            let ids: Vec<u32> = anomalies
                .iter()
                .filter(|a| m.forbids(a.class))
                .map(|a| a.id)
                .collect();
            let cut = incomplete
                .iter()
                .any(|&(base, order)| m.forbids(AnomalyClass::Cycle { base, order }));
            let verdict = if !ids.is_empty() {
                Verdict::Inconsistent
            } else if cut {
                Verdict::Unknown
            } else {
                Verdict::Consistent
            };
            ModelVerdict {
                model: name,
                verdict,
                anomalies: ids,
            }
        })
        .collect()
}

/// The lowest-rank inconsistent model; ties go to the first in `MODELS`.
pub(crate) fn weakest(verdicts: &[ModelVerdict]) -> Option<String> {
    MODELS
        .iter()
        .filter(|m| {
            verdicts
                .iter()
                .any(|v| v.model == m.name && v.verdict == Verdict::Inconsistent)
        })
        .min_by_key(|m| m.rank)
        .map(|m| m.name.to_string())
}
