//! Result domains of a skeleton and the histories they give.
//!
//! Tokens are numbered in transaction then micro-operation order. A
//! result is listed when some completion could produce it under some
//! model. Every version a completion holds has a trace that is a prefix
//! of its row's chain, and the oracle's chains (`chain.rs`) satisfy:
//! the first token creates the row (`ins` or `ups`), no `ins` follows,
//! no token follows a delete, and one transaction's tokens keep its
//! program order. A read never returns a tombstone, and a returned
//! predicate row carries its version's `attr`, which the trace fixes. So
//! item reads return `[]` or such a trace (no delete token), upserts
//! such a trace ending in their own token, predicate reads per row
//! nothing or such a trace whose `attr` satisfies the predicate, `COUNT`
//! at most the number of rows with such a matching trace, and `SUM` a
//! subset of their weights. With `full_results` every duplicate-free
//! token sequence of the row, every `attr` and every count and subset
//! within the rows is listed instead.

use super::SyntaxBounds;
use super::layout::Layout;
use super::skeleton::Plan;
use crate::build::strip_results;
use crate::enumerate::{Letter, OpKind};
use anomaly_history::io::History;
use anomaly_history::{AggFn, Family, Header, Mop, Op, OpType, Pred, PredRow, Trace};

/// A write of the skeleton.
#[derive(Debug, Clone, Copy)]
pub(crate) struct W {
    pub row: u64,
    pub tok: u64,
    pub kind: OpKind,
    pub txn: usize,
    pub attr: i64,
}

/// A trace and the `attr` of its version.
type Version = (Trace, i64);

/// What the result domains depend on.
pub(crate) struct Ctx<'a> {
    pub rows: u64,
    pub attrs: &'a [i64],
    pub preds: &'a [Pred],
    pub max_trace: usize,
    pub full: bool,
    /// Per row id (index 0 unused): group and weight exponent.
    pub grp: Vec<i16>,
    pub wbit: Vec<u32>,
    pub writes: Vec<W>,
}

impl Ctx<'_> {
    /// Traces of `row` up to `max` long, with the `attr` of the version.
    pub(crate) fn traces(&self, row: u64, max: usize) -> Vec<Version> {
        let pool: Vec<W> = self
            .writes
            .iter()
            .copied()
            .filter(|w| w.row == row)
            .collect();
        let mut out = Vec::new();
        let mut cur = Vec::new();
        self.grow(&pool, &mut cur, max, &mut out);
        out
    }

    fn grow(&self, pool: &[W], cur: &mut Vec<W>, max: usize, out: &mut Vec<Version>) {
        if !cur.is_empty() {
            let attr = version_attr(cur);
            out.push((cur.iter().map(|w| w.tok).collect(), attr));
        }
        if cur.len() == max {
            return;
        }
        for w in pool {
            if cur.iter().any(|c| c.tok == w.tok) || !self.may_follow(cur, w) {
                continue;
            }
            cur.push(*w);
            self.grow(pool, cur, max, out);
            cur.pop();
        }
    }

    pub(crate) fn may_follow(&self, cur: &[W], w: &W) -> bool {
        if self.full {
            return true;
        }
        let kind_ok = if cur.is_empty() {
            matches!(w.kind, OpKind::Ins | OpKind::Ups)
        } else {
            matches!(w.kind, OpKind::Ap | OpKind::Mv | OpKind::Ups)
        };
        // Tokens are numbered in program order within a transaction.
        kind_ok && !cur.iter().any(|c| c.txn == w.txn && c.tok > w.tok)
    }

    pub(crate) fn grp_of(&self, row: u64) -> i16 {
        usize::try_from(row)
            .ok()
            .and_then(|r| self.grp.get(r))
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn wbit_of(&self, row: u64) -> u32 {
        usize::try_from(row)
            .ok()
            .and_then(|r| self.wbit.get(r))
            .copied()
            .unwrap_or(0)
    }

    /// Rows that some version satisfying `p` may hold, ascending.
    pub(crate) fn could_match(&self, p: &Pred) -> Vec<u64> {
        (1..=self.rows)
            .filter(|&r| {
                let g = self.grp_of(r);
                self.full || self.traces(r, usize::MAX).iter().any(|v| p.sat(v.1, g))
            })
            .collect()
    }

    fn domain(&self, l: Letter, tok: u64, ok: bool) -> Vec<Mop> {
        let (tbl, id, attr) = (0u16, l.row, l.attr);
        let (wbit, grp) = (self.wbit_of(id), self.grp_of(id));
        let m = match l.kind {
            OpKind::Ap => Mop::Ap { tbl, id, tok },
            OpKind::Mv => Mop::Mv { tbl, id, tok, attr },
            OpKind::Del => Mop::Del { tbl, id, tok },
            OpKind::Ins => Mop::Ins {
                tbl,
                id,
                tok,
                attr,
                wbit,
                grp,
            },
            OpKind::Ups => {
                let ups = |out| Mop::Ups {
                    tbl,
                    id,
                    tok,
                    attr,
                    wbit,
                    grp,
                    out,
                };
                if !ok {
                    return vec![ups(None)];
                }
                let max = self.max_trace;
                return self
                    .traces(id, max)
                    .into_iter()
                    .filter(|v| v.0.last() == Some(&tok))
                    .map(|v| ups(Some(v.0)))
                    .collect();
            }
            OpKind::R => {
                let read = |out| Mop::R {
                    tbl,
                    id,
                    lock: false,
                    out,
                };
                if !ok {
                    return vec![read(None)];
                }
                let mut outs = vec![read(Some(Vec::new()))];
                outs.extend(
                    self.traces(id, self.max_trace)
                        .into_iter()
                        .map(|v| read(Some(v.0))),
                );
                return outs;
            }
            OpKind::Pr | OpKind::Count | OpKind::Sum => return self.pred_domain(l, ok),
        };
        vec![m]
    }

    fn pred_domain(&self, l: Letter, ok: bool) -> Vec<Mop> {
        let tbl = 0u16;
        let base = self.preds.get(l.pred).copied().unwrap_or(Pred {
            lo: None,
            hi: None,
            grp: None,
        });
        if l.kind == OpKind::Pr {
            let read = |out| Mop::Pr {
                tbl,
                pred: base,
                lock: false,
                out,
            };
            if !ok {
                return vec![read(None)];
            }
            return self
                .pred_rows(&base)
                .into_iter()
                .map(|r| read(Some(r)))
                .collect();
        }
        let pred = Pred {
            grp: Some(0),
            ..base
        };
        let func = if l.kind == OpKind::Count {
            AggFn::Count
        } else {
            AggFn::Sum
        };
        let agg = |out| Mop::Agg {
            tbl,
            pred,
            func,
            out,
        };
        if !ok {
            return vec![agg(None)];
        }
        let rows = self.could_match(&pred);
        let values: Vec<u64> = if func == AggFn::Count {
            (0..=rows.len() as u64).collect()
        } else {
            (0u64..1 << rows.len())
                .map(|mask| {
                    let bits = rows.iter().enumerate().filter(|(i, _)| mask >> i & 1 == 1);
                    bits.map(|(_, r)| 1u64 << self.wbit_of(*r).min(63)).sum()
                })
                .collect()
        };
        values
            .into_iter()
            .map(|v| agg(Some(v.to_string())))
            .collect()
    }

    /// Every returned-row set: per row nothing or one matching version.
    fn pred_rows(&self, p: &Pred) -> Vec<Vec<PredRow>> {
        let mut sets: Vec<Vec<PredRow>> = vec![Vec::new()];
        for row in 1..=self.rows {
            let mut choices: Vec<Option<PredRow>> = vec![None];
            for (trace, attr) in self.traces(row, self.max_trace) {
                if self.full {
                    choices.extend(self.attrs.iter().map(|&a| {
                        Some(PredRow {
                            id: row,
                            trace: trace.clone(),
                            attr: a,
                        })
                    }));
                } else if p.sat(attr, self.grp_of(row)) {
                    choices.push(Some(PredRow {
                        id: row,
                        trace,
                        attr,
                    }));
                }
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
}

/// `attr` of the version whose trace is `ws` (ADR 0010: an updating
/// `ups` keeps it).
pub(crate) fn version_attr(ws: &[W]) -> i64 {
    let mut attr = 0;
    for (i, w) in ws.iter().enumerate() {
        match w.kind {
            OpKind::Ins | OpKind::Mv => attr = w.attr,
            OpKind::Ups if i == 0 => attr = w.attr,
            _ => {}
        }
    }
    attr
}

/// Writes of `txns` with tokens numbered in transaction then
/// micro-operation order, and per micro-operation its token (0 for reads).
pub(crate) fn number(txns: &[(OpType, Vec<Letter>)]) -> (Vec<W>, Vec<Vec<u64>>) {
    let mut writes = Vec::new();
    let mut toks = Vec::new();
    let mut next = 1u64;
    for (ti, (_, letters)) in txns.iter().enumerate() {
        let mut t = Vec::new();
        for l in letters {
            if matches!(
                l.kind,
                OpKind::Ap | OpKind::Mv | OpKind::Ins | OpKind::Del | OpKind::Ups
            ) {
                writes.push(W {
                    row: l.row,
                    tok: next,
                    kind: l.kind,
                    txn: ti,
                    attr: l.attr,
                });
                t.push(next);
                next += 1;
            } else {
                t.push(0);
            }
        }
        toks.push(t);
    }
    (writes, toks)
}

/// Result domains per transaction and micro-operation.
pub(crate) fn domains(b: &SyntaxBounds, plan: &Plan<'_>) -> Vec<Vec<Vec<Mop>>> {
    let (writes, toks) = number(&plan.txns);
    let ids = 0..=b.rows;
    let cx = Ctx {
        rows: b.rows,
        attrs: &b.attrs,
        preds: &b.preds,
        max_trace: b.max_trace,
        full: b.full_results,
        grp: ids.clone().map(|_| 0).collect(),
        wbit: ids.map(|r| u32::try_from(r).unwrap_or(0)).collect(),
        writes,
    };
    plan.txns
        .iter()
        .zip(&toks)
        .map(|((o, letters), t)| {
            let ok = *o == OpType::Ok;
            letters
                .iter()
                .zip(t)
                .map(|(l, &tok)| cx.domain(*l, tok, ok))
                .collect()
        })
        .collect()
}

/// The history of `plan` with the chosen results `txns`.
pub(crate) fn history(plan: &Plan<'_>, txns: &[Vec<Mop>]) -> History {
    let outcomes: Vec<OpType> = plan.txns.iter().map(|t| t.0).collect();
    lay_out(&outcomes, plan.layout, txns)
}

/// Operations for transactions with these outcomes and micro-operations
/// (results as an `ok` completion records them) in layout `lay`.
pub(crate) fn lay_out(outcomes: &[OpType], lay: &Layout, txns: &[Vec<Mop>]) -> History {
    let mut ops = Vec::with_capacity(lay.events.len());
    for (pos, &(t, done)) in lay.events.iter().enumerate() {
        let outcome = outcomes[t];
        let (kind, txn): (OpType, Vec<Mop>) = if !done {
            (OpType::Invoke, txns[t].iter().map(strip_results).collect())
        } else if outcome == OpType::Ok {
            (outcome, txns[t].clone())
        } else {
            (outcome, txns[t].iter().map(strip_results).collect())
        };
        ops.push(Op {
            index: pos as u64,
            process: lay.process[t],
            session: lay.session[t],
            kind,
            time: pos as u64,
            txn,
            endpoint: None,
            error: None,
        });
    }
    History {
        header: Header {
            v: anomaly_history::HISTORY_VERSION,
            workload: Family::C,
            tables: vec!["t".into()],
            indexed: vec![],
            target: "syntactic".into(),
            seed: 0,
            profile: None,
        },
        ops,
    }
}

/// Call `f` with every history of `plan`.
pub(crate) fn for_each_history(b: &SyntaxBounds, plan: &Plan<'_>, f: &mut dyn FnMut(&History)) {
    let doms = domains(b, plan);
    let flat: Vec<&Vec<Mop>> = doms.iter().flatten().collect();
    if flat.iter().any(|d| d.is_empty()) {
        return;
    }
    let mut pick = vec![0usize; flat.len()];
    loop {
        let mut it = pick.iter();
        let txns: Vec<Vec<Mop>> = doms
            .iter()
            .map(|t| {
                t.iter()
                    .map(|d| d[*it.next().unwrap_or(&0)].clone())
                    .collect()
            })
            .collect();
        f(&history(plan, &txns));
        let mut carried = true;
        for (i, p) in pick.iter_mut().enumerate() {
            *p += 1;
            if *p < flat[i].len() {
                carried = false;
                break;
            }
            *p = 0;
        }
        if carried {
            return;
        }
    }
}
