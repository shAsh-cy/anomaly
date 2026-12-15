//! Large benchmark histories: generated transactions executed one after
//! another against an in-memory table set, so every result is what a
//! serial database returns. The reference engine keeps every version and
//! its ground truth, which does not scale to a million operations; this
//! executor keeps only the current state. Deterministic for a seed.

use anomaly_adapters::common::{pow2_decimal, sum_decimals};
use anomaly_history::io::History;
use anomaly_history::{AggFn, Family, Mop, Op, OpType, PredRow, Trace};
use anomaly_workload::{GenParams, Generator};
use std::collections::{BTreeMap, VecDeque};

/// Client processes the transactions rotate over.
pub const PROCESSES: u32 = 4;

#[derive(Debug, Clone, Default)]
struct Row {
    trace: Trace,
    attr: i64,
    grp: i16,
    wbit: u32,
}

/// The live rows only, so reads and scans cost the live set, not every
/// row ever written.
#[derive(Debug, Default)]
struct Db {
    rows: BTreeMap<(u16, u64), Row>,
    /// Ids per table in insertion order; entries whose row was deleted
    /// since are skipped when popped.
    order: BTreeMap<u16, VecDeque<u64>>,
}

impl Db {
    fn live(&mut self, tbl: u16, id: u64) -> Option<&mut Row> {
        self.rows.get_mut(&(tbl, id))
    }

    fn insert(&mut self, tbl: u16, id: u64, tok: u64, attr: i64, wbit: u32, grp: i16) {
        self.order.entry(tbl).or_default().push_back(id);
        self.rows.insert(
            (tbl, id),
            Row {
                trace: vec![tok],
                attr,
                grp,
                wbit,
            },
        );
    }

    fn scan(&self, tbl: u16, pred: &anomaly_history::Pred) -> Vec<(&u64, &Row)> {
        self.rows
            .range((tbl, 0)..=(tbl, u64::MAX))
            .filter(|(_, r)| pred.sat(r.attr, r.grp))
            .map(|((_, id), r)| (id, r))
            .collect()
    }

    /// Execute one micro-operation and return it with its result.
    fn exec(&mut self, m: &Mop) -> Mop {
        let mut out = m.clone();
        match &mut out {
            Mop::R { tbl, id, out, .. } => {
                *out = Some(
                    self.live(*tbl, *id)
                        .map_or_else(Vec::new, |r| r.trace.clone()),
                );
            }
            Mop::Ap { tbl, id, tok } => {
                if let Some(r) = self.live(*tbl, *id) {
                    r.trace.push(*tok);
                }
            }
            Mop::Mv { tbl, id, tok, attr } => {
                if let Some(r) = self.live(*tbl, *id) {
                    r.trace.push(*tok);
                    r.attr = *attr;
                }
            }
            Mop::Del { tbl, id, .. } => {
                self.rows.remove(&(*tbl, *id));
            }
            Mop::Ins {
                tbl,
                id,
                tok,
                attr,
                wbit,
                grp,
            } => {
                self.insert(*tbl, *id, *tok, *attr, *wbit, *grp);
            }
            Mop::Ups {
                tbl,
                id,
                tok,
                attr,
                wbit,
                grp,
                out,
            } => {
                if let Some(r) = self.live(*tbl, *id) {
                    r.trace.push(*tok);
                    *out = Some(r.trace.clone());
                } else {
                    self.insert(*tbl, *id, *tok, *attr, *wbit, *grp);
                    *out = Some(vec![*tok]);
                }
            }
            Mop::Pr { tbl, pred, out, .. } => {
                let rows = self.scan(*tbl, pred);
                *out = Some(
                    rows.into_iter()
                        .map(|(id, r)| PredRow {
                            id: *id,
                            trace: r.trace.clone(),
                            attr: r.attr,
                        })
                        .collect(),
                );
            }
            Mop::Agg {
                tbl,
                pred,
                func,
                out,
            } => {
                let rows = self.scan(*tbl, pred);
                *out = Some(match func {
                    AggFn::Count => rows.len().to_string(),
                    AggFn::Sum => {
                        let parts: Vec<String> =
                            rows.iter().map(|(_, r)| pow2_decimal(r.wbit)).collect();
                        sum_decimals(parts.iter().map(String::as_str))
                            .unwrap_or_else(|_| "0".into())
                    }
                });
            }
        }
        out
    }
}

fn op(index: u64, process: u32, kind: OpType, txn: Vec<Mop>) -> Op {
    Op {
        index,
        process,
        session: process,
        kind,
        time: index * 1000,
        txn,
        endpoint: None,
        error: None,
    }
}

/// Live rows per table above which the oldest rows are deleted.
pub const LIVE_LIMIT: usize = 32;
/// Delete tokens start here, above any generator token.
const DELETE_TOKENS: u64 = 1 << 40;

impl Db {
    /// Delete micro-operations for the oldest live rows of tables holding
    /// more than `LIVE_LIMIT`, at most eight.
    fn cleanup(&mut self, next_tok: &mut u64) -> Vec<Mop> {
        let mut out = Vec::new();
        for (tbl, ids) in &mut self.order {
            let mut live = self.rows.range((*tbl, 0)..=(*tbl, u64::MAX)).count();
            while live > LIVE_LIMIT && out.len() < 8 {
                let Some(id) = ids.pop_front() else { break };
                if self.rows.contains_key(&(*tbl, id)) {
                    out.push(Mop::Del {
                        tbl: *tbl,
                        id,
                        tok: *next_tok,
                    });
                    *next_tok += 1;
                    live -= 1;
                }
            }
        }
        out
    }
}

/// A serial history of `family` with `txns` transactions after any setup.
/// Except in family D, a transaction of deletes of the oldest rows runs
/// whenever a table holds more than `LIVE_LIMIT` live rows, so predicate
/// results, and the history, grow linearly with the number of
/// transactions rather than quadratically.
pub fn history(family: Family, seed: u64, txns: u64) -> History {
    let mut g = Generator::new(family, seed, GenParams::default());
    let mut header = g.header();
    header.target = "serial".into();
    let mut db = Db::default();
    let mut ops = Vec::with_capacity(usize::try_from(txns * 2).unwrap_or(0));
    let mut del_tok = DELETE_TOKENS;
    let mut pending = g.setup();
    let mut done_txns = 0u64;
    while done_txns < txns || pending.is_some() {
        let txn = if let Some(t) = pending.take() {
            t
        } else {
            done_txns += 1;
            g.next_plan().txn
        };
        let p = u32::try_from((ops.len() as u64 / 2) % u64::from(PROCESSES)).unwrap_or(0);
        let done: Vec<Mop> = txn.iter().map(|m| db.exec(m)).collect();
        let n = ops.len() as u64;
        ops.push(op(n, p, OpType::Invoke, txn));
        ops.push(op(n + 1, p, OpType::Ok, done));
        if family != Family::D {
            let dels = db.cleanup(&mut del_tok);
            if !dels.is_empty() {
                pending = Some(dels);
            }
        }
    }
    History { header, ops }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_core::check::{CheckOptions, check};
    use anomaly_history::Verdict;

    #[test]
    fn serial_histories_are_strictly_serializable() {
        for f in [Family::A, Family::B, Family::C, Family::D] {
            let h = history(f, 3, 400);
            assert_eq!(h.ops.len() % 2, 0);
            let r = check(&h, &CheckOptions::default());
            assert!(
                r.models.iter().all(|m| m.verdict == Verdict::Consistent),
                "{f:?}: {:?}",
                r.anomalies
                    .iter()
                    .map(|a| a.name.clone())
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(history(Family::D, 1, 10).ops, history(Family::D, 1, 10).ops);
    }
}
