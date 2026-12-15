//! Result domains and operation layout for the bounded enumerator.

use super::{Bounds, Letter, OpKind};
use crate::build::strip_results;
use anomaly_history::io::History;
use anomaly_history::{AggFn, Family, Header, Mop, Op, OpType, Pred, PredRow, Trace};

/// A write token known to the enumerator.
#[derive(Debug, Clone, Copy)]
struct Tok {
    row: u64,
    token: u64,
    inserts: bool,
    deletes: bool,
}

/// Result domains per transaction and micro-operation, and the outcome
/// per transaction. Writes have a one-element domain.
pub(super) fn domains(
    b: &Bounds,
    plan: &[(OpType, Vec<Letter>)],
) -> (Vec<Vec<Vec<Mop>>>, Vec<OpType>) {
    let toks = tokens(b, plan);
    let mut next = if b.setup { b.rows + 1 } else { 1 };
    let mut out = Vec::with_capacity(plan.len());
    for (outcome, letters) in plan {
        let ok = *outcome == OpType::Ok;
        let mut txn = Vec::with_capacity(letters.len());
        for l in letters {
            let tok = next;
            if matches!(
                l.kind,
                OpKind::Ap | OpKind::Mv | OpKind::Ins | OpKind::Del | OpKind::Ups
            ) {
                next += 1;
            }
            txn.push(domain(b, &toks, *l, tok, ok));
        }
        out.push(txn);
    }
    (out, plan.iter().map(|p| p.0).collect())
}

fn tokens(b: &Bounds, plan: &[(OpType, Vec<Letter>)]) -> Vec<Tok> {
    let mut v = Vec::new();
    if b.setup {
        v.extend((1..=b.rows).map(|r| Tok {
            row: r,
            token: r,
            inserts: true,
            deletes: false,
        }));
    }
    let mut next = if b.setup { b.rows + 1 } else { 1 };
    for l in plan.iter().flat_map(|p| &p.1) {
        let (inserts, deletes) = match l.kind {
            OpKind::Ins | OpKind::Ups => (true, false),
            OpKind::Del => (false, true),
            OpKind::Ap | OpKind::Mv => (false, false),
            _ => continue,
        };
        v.push(Tok {
            row: l.row,
            token: next,
            inserts,
            deletes,
        });
        next += 1;
    }
    v
}

/// Non-empty duplicate-free token sequences of `row` starting with an
/// inserting token, without delete tokens, up to `max` long.
fn traces(toks: &[Tok], row: u64, max: usize) -> Vec<Trace> {
    let pool: Vec<&Tok> = toks.iter().filter(|t| t.row == row && !t.deletes).collect();
    let mut out = Vec::new();
    let mut layer: Vec<Trace> = pool
        .iter()
        .filter(|t| t.inserts)
        .map(|t| vec![t.token])
        .collect();
    for _ in 0..max {
        out.extend(layer.iter().cloned());
        let mut next = Vec::new();
        for t in &layer {
            for p in &pool {
                if !t.contains(&p.token) {
                    let mut u = t.clone();
                    u.push(p.token);
                    next.push(u);
                }
            }
        }
        layer = next;
    }
    out
}

fn domain(b: &Bounds, toks: &[Tok], l: Letter, tok: u64, ok: bool) -> Vec<Mop> {
    let (tbl, id) = (0u16, l.row);
    let wbit = u32::try_from(l.row).unwrap_or(0);
    let (attr, grp) = (l.attr, 0);
    match l.kind {
        OpKind::Ap => vec![Mop::Ap { tbl, id, tok }],
        OpKind::Mv => vec![Mop::Mv { tbl, id, tok, attr }],
        OpKind::Ins => vec![Mop::Ins {
            tbl,
            id,
            tok,
            attr,
            wbit,
            grp,
        }],
        OpKind::Del => vec![Mop::Del { tbl, id, tok }],
        OpKind::R => {
            let mut outs: Vec<Option<Trace>> = vec![Some(Vec::new())];
            outs.extend(traces(toks, id, b.max_trace).into_iter().map(Some));
            if !ok {
                outs = vec![None];
            }
            let read = |out| Mop::R {
                tbl,
                id,
                lock: false,
                out,
            };
            outs.into_iter().map(read).collect()
        }
        OpKind::Ups => {
            let mut outs: Vec<Option<Trace>> = traces(toks, id, b.max_trace)
                .into_iter()
                .filter(|t| t.last() == Some(&tok))
                .map(Some)
                .collect();
            if !ok || outs.is_empty() {
                outs = vec![None];
            }
            let upsert = |out| Mop::Ups {
                tbl,
                id,
                tok,
                attr,
                wbit,
                grp,
                out,
            };
            outs.into_iter().map(upsert).collect()
        }
        OpKind::Pr | OpKind::Count | OpKind::Sum => pred_domain(b, toks, l, ok),
    }
}

fn pred_domain(b: &Bounds, toks: &[Tok], l: Letter, ok: bool) -> Vec<Mop> {
    let tbl = 0u16;
    let pred = b.preds.get(l.pred).copied().unwrap_or(Pred {
        lo: None,
        hi: None,
        grp: None,
    });
    if l.kind == OpKind::Pr {
        let read = |out| Mop::Pr {
            tbl,
            pred,
            lock: false,
            out,
        };
        if !ok {
            return vec![read(None)];
        }
        return pred_rows(b, toks)
            .into_iter()
            .map(|r| read(Some(r)))
            .collect();
    }
    let func = if l.kind == OpKind::Count {
        AggFn::Count
    } else {
        AggFn::Sum
    };
    // Format 2: an aggregate names a group; every row is in group 0.
    let pred = Pred {
        grp: pred.grp.or(Some(0)),
        ..pred
    };
    let aggregate = |out| Mop::Agg {
        tbl,
        pred,
        func,
        out,
    };
    if !ok {
        return vec![aggregate(None)];
    }
    agg_values(b, func)
        .into_iter()
        .map(|v| aggregate(Some(v)))
        .collect()
}

/// Every returned-row set: per row nothing, or one trace with one `attr`.
fn pred_rows(b: &Bounds, toks: &[Tok]) -> Vec<Vec<PredRow>> {
    let mut sets: Vec<Vec<PredRow>> = vec![Vec::new()];
    for row in 1..=b.rows {
        let mut choices: Vec<Option<PredRow>> = vec![None];
        for t in traces(toks, row, b.max_trace) {
            choices.extend(b.attrs.iter().map(|&attr| {
                Some(PredRow {
                    id: row,
                    trace: t.clone(),
                    attr,
                })
            }));
        }
        let mut next = Vec::with_capacity(sets.len() * choices.len());
        for s in &sets {
            for c in &choices {
                let mut u = s.clone();
                u.extend(c.iter().cloned());
                next.push(u);
            }
        }
        sets = next;
    }
    sets
}

/// `COUNT` values 0 to `rows`; `SUM` values over every subset of rows,
/// row `r` weighing `2^r`.
fn agg_values(b: &Bounds, func: AggFn) -> Vec<String> {
    if func == AggFn::Count {
        return (0..=b.rows).map(|n| n.to_string()).collect();
    }
    let rows = u32::try_from(b.rows).unwrap_or(0).min(60);
    (0u64..(1u64 << rows))
        .map(|mask| (mask << 1).to_string())
        .collect()
}

/// Lay the transactions out: setup on process 0, then transaction `i` on
/// process `i + 1`, concurrent or one after another.
pub(super) fn lay_out(
    b: &Bounds,
    serial: bool,
    outcomes: &[OpType],
    txns: Vec<Vec<Mop>>,
) -> History {
    let mut ops: Vec<Op> = Vec::new();
    let mut push = |process: u32, kind: OpType, txn: Vec<Mop>| {
        let index = ops.len() as u64;
        ops.push(Op {
            index,
            process,
            session: process,
            kind,
            time: index,
            txn,
            endpoint: None,
            error: None,
        });
    };
    if b.setup {
        let setup: Vec<Mop> = (1..=b.rows)
            .map(|r| Mop::Ins {
                tbl: 0,
                id: r,
                tok: r,
                attr: b.attrs.first().copied().unwrap_or(0),
                wbit: u32::try_from(r).unwrap_or(0),
                grp: 0,
            })
            .collect();
        push(0, OpType::Invoke, setup.clone());
        push(0, OpType::Ok, setup);
    }
    let complete = |kind: OpType, mops: Vec<Mop>| -> Option<(OpType, Vec<Mop>)> {
        match kind {
            OpType::Invoke => None,
            OpType::Ok => Some((kind, mops)),
            OpType::Fail | OpType::Info => Some((kind, mops.iter().map(strip_results).collect())),
        }
    };
    let entries: Vec<(u32, OpType, Vec<Mop>)> = (1u32..)
        .zip(outcomes.iter().zip(txns))
        .map(|(p, (k, m))| (p, *k, m))
        .collect();
    if serial {
        for (p, k, m) in entries {
            push(p, OpType::Invoke, m.iter().map(strip_results).collect());
            if let Some((k, m)) = complete(k, m) {
                push(p, k, m);
            }
        }
    } else {
        for (p, _, m) in &entries {
            push(*p, OpType::Invoke, m.iter().map(strip_results).collect());
        }
        for (p, k, m) in entries {
            if let Some((k, m)) = complete(k, m) {
                push(p, k, m);
            }
        }
    }
    History {
        header: Header {
            v: anomaly_history::HISTORY_VERSION,
            workload: Family::C,
            tables: vec!["t".into()],
            indexed: vec![],
            target: "enumerated".into(),
            seed: 0,
            profile: None,
        },
        ops,
    }
}
