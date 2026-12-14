//! Full justifications for witness edges, built from the compact `Why`.

use crate::ctx::Ctx;
use crate::edges::Edge;
use crate::pindex::sat;
use crate::store::{NONE, WKind};
use anomaly_history::{Justification, VersionInfo, WitnessEdge};

/// The report form of one edge.
pub(crate) fn witness_edge(c: &Ctx<'_>, e: &Edge) -> WitnessEdge {
    WitnessEdge {
        from: e.from,
        to: e.to,
        kind: e.label.kind(),
        source: e.source,
        proof: justify(c, e.why),
    }
}

fn opt(x: u32) -> Option<u32> {
    (x != NONE).then_some(x)
}

/// Build the justification for reason `why`.
pub(crate) fn justify(c: &Ctx<'_>, why: u32) -> Justification {
    let Some(why) = c.e.whys.get(why as usize) else {
        return empty();
    };
    let mut ops = why.ops.to_vec();
    ops.dedup();
    let Some(info) = c.s.rows.get(why.row as usize) else {
        return Justification {
            rule: why.rule,
            ops,
            ..empty()
        };
    };
    let row = why.row;
    let mut versions = Vec::with_capacity(info.chain.len() + 2);
    versions.push(VersionInfo {
        token: None,
        tombstone: false,
        attr: None,
        sat: why.pred.map(|_| false),
        writer: None,
    });
    for k in 1..=info.chain.len() {
        let tok = info.chain[k - 1];
        let wr = c.s.writer(row, tok);
        versions.push(VersionInfo {
            token: Some(tok),
            tombstone: wr.is_some_and(|x| x.kind == WKind::Del),
            attr: info.attrs.get(k).copied().flatten(),
            sat: why.pred.and_then(|pred| sat(info, k, &pred)),
            writer: wr.map(|x| x.txn),
        });
    }
    if let Some(tw) = c.s.writes.get(why.tail as usize) {
        let attr = matches!(tw.kind, WKind::Ins | WKind::Mv).then_some(tw.attr);
        let sat = match (why.pred, tw.kind) {
            (Some(_), WKind::Del) => Some(false),
            (Some(pred), _) => match (attr, pred.grp) {
                (Some(a), Some(_)) => info.grp.map(|g| pred.sat(a, g)),
                (Some(a), None) => Some(pred.sat(a, 0)),
                (None, _) => None,
            },
            (None, _) => None,
        };
        versions.push(VersionInfo {
            token: Some(tw.tok),
            tombstone: tw.kind == WKind::Del,
            attr,
            sat,
            writer: Some(tw.txn),
        });
    }
    Justification {
        rule: why.rule,
        tbl: Some(info.tbl),
        row: Some(info.id),
        pred: why.pred,
        versions,
        candidates: why.cand,
        observed: opt(why.observed),
        ops,
    }
}

fn empty() -> Justification {
    Justification {
        rule: anomaly_history::RuleId::Realtime,
        tbl: None,
        row: None,
        pred: None,
        versions: Vec::new(),
        candidates: None,
        observed: None,
        ops: Vec::new(),
    }
}
