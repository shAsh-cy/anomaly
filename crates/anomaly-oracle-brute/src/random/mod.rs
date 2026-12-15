//! Random adversarial histories.
//!
//! Transactions run one after another against a tiny simulated table, so
//! most results are what a serial database would return; then, with a
//! configurable chance per result, the result is corrupted (stale or
//! shuffled traces, dropped or invented rows, wrong `attr`, wrong aggregate,
//! unknown). Outcomes are `ok`, `fail`, `info` or missing; real-time
//! windows overlap. The histories need not be realisable. Seeded with
//! `SplitMix64` only, so a seed always gives the same history.

use anomaly_history::io::History;
use anomaly_history::rng::SplitMix64;
use anomaly_history::{AggFn, Family, Header, Mop, OpType, Pred, PredRow, Trace};
use layout::layout;
use std::collections::BTreeMap;

mod layout;

/// Parameters of `random_history`. Chances are per mille.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomParams {
    /// Most transactions (at least 1 are generated).
    pub max_txns: u64,
    /// Most micro-operations per transaction.
    pub max_mops: u64,
    /// Tables used.
    pub tables: u16,
    /// Row ids per table (`1..=rows`).
    pub rows: u64,
    /// Largest `attr` value written or used in predicates (from 0).
    pub max_attr: i64,
    /// Processes and sessions to draw from.
    pub processes: u32,
    /// Sessions to draw from.
    pub sessions: u32,
    /// Chance that a recorded result is corrupted.
    pub corrupt: u64,
    /// Chance of a `fail` outcome.
    pub fail: u64,
    /// Chance of an `info` outcome.
    pub info: u64,
    /// Chance of an invoke with no completion.
    pub missing: u64,
}

impl Default for RandomParams {
    fn default() -> Self {
        RandomParams {
            max_txns: 4,
            max_mops: 3,
            tables: 1,
            rows: 2,
            max_attr: 2,
            processes: 3,
            sessions: 2,
            corrupt: 150,
            fail: 100,
            info: 100,
            missing: 30,
        }
    }
}

/// Simulated state of one row.
#[derive(Debug, Clone, Default)]
struct Row {
    trace: Trace,
    attr: i64,
    live: bool,
    existed: bool,
}

/// The generator state.
struct Gen<'a> {
    rng: SplitMix64,
    p: &'a RandomParams,
    db: BTreeMap<(u16, u64), Row>,
    /// Every trace a row has had, for stale results.
    seen: BTreeMap<(u16, u64), Vec<Trace>>,
    next_tok: u64,
}

/// A random history for `seed`.
pub fn random_history(seed: u64, params: &RandomParams) -> History {
    let mut g = Gen {
        rng: SplitMix64::new(seed),
        p: params,
        db: BTreeMap::new(),
        seen: BTreeMap::new(),
        next_tok: 1,
    };
    let families = [Family::A, Family::B, Family::C, Family::D, Family::E];
    let fam = families[usize::try_from(g.rng.below(5)).unwrap_or(0)];
    let n = 1 + g.rng.below(params.max_txns.max(1));
    let mut txns = Vec::new();
    for _ in 0..n {
        txns.push(g.txn());
    }
    History {
        header: Header {
            v: anomaly_history::HISTORY_VERSION,
            workload: fam,
            tables: (0..params.tables.max(1)).map(|i| format!("t{i}")).collect(),
            indexed: vec![],
            target: "random".into(),
            seed,
            profile: None,
        },
        ops: layout(&mut g.rng, params, txns),
    }
}

/// Wbit and grp are fixed per row: derived from the id. Weights are
/// distinct within a group for ids up to 125 (format 2: `wbit` at most
/// `MAX_WBIT`).
fn row_wbit(id: u64) -> u32 {
    u32::try_from(id % u64::from(anomaly_history::MAX_WBIT + 1)).unwrap_or(0)
}

fn row_grp(id: u64) -> i16 {
    i16::try_from(id % 2).unwrap_or(0)
}

impl Gen<'_> {
    fn pick_attr(&mut self) -> i64 {
        let span = u64::try_from(self.p.max_attr.max(0)).unwrap_or(0) + 1;
        i64::try_from(self.rng.below(span)).unwrap_or(0)
    }

    /// A predicate; aggregates (`in_grp`) always name a group (format 2).
    fn pick_pred(&mut self, in_grp: bool) -> Pred {
        let a = self.pick_attr();
        let b = self.pick_attr();
        let (lo, hi) = (a.min(b), a.max(b));
        let grp = (in_grp || self.rng.chance(1, 4)).then(|| row_grp(self.rng.below(2)));
        match self.rng.below(3) {
            0 => Pred {
                lo: Some(a),
                hi: None,
                grp,
            },
            1 => Pred {
                lo: None,
                hi: Some(a),
                grp,
            },
            _ => Pred {
                lo: Some(lo),
                hi: Some(hi),
                grp,
            },
        }
    }

    /// One transaction: (outcome, completed micro-operations).
    fn txn(&mut self) -> (OpType, Vec<Mop>) {
        let mut ws = self.db.clone();
        let mut mops = Vec::new();
        let mut failed = false;
        let count = 1 + self.rng.below(self.p.max_mops.max(1));
        for _ in 0..count {
            let tbl = u16::try_from(self.rng.below(u64::from(self.p.tables.max(1)))).unwrap_or(0);
            let id = 1 + self.rng.below(self.p.rows.max(1));
            let m = self.mop(&mut ws, tbl, id, &mut failed);
            mops.push(m);
        }
        let roll = self.rng.below(1000);
        let p = self.p;
        let kind = if failed || roll < p.fail {
            OpType::Fail
        } else if roll < p.fail + p.info {
            OpType::Info
        } else if roll < p.fail + p.info + p.missing {
            OpType::Invoke // no completion
        } else {
            OpType::Ok
        };
        let applies = match kind {
            OpType::Ok => true,
            OpType::Fail => false,
            OpType::Info | OpType::Invoke => self.rng.chance(1, 2),
        };
        if applies {
            for (k, row) in &ws {
                self.seen.entry(*k).or_default().push(row.trace.clone());
            }
            self.db = ws;
        }
        (kind, mops)
    }

    fn mop(
        &mut self,
        ws: &mut BTreeMap<(u16, u64), Row>,
        tbl: u16,
        id: u64,
        failed: &mut bool,
    ) -> Mop {
        let tok = self.next_tok;
        let row = ws.entry((tbl, id)).or_default();
        match self.rng.below(9) {
            0 | 1 => {
                let out = if row.live {
                    row.trace.clone()
                } else {
                    Vec::new()
                };
                let lock = self.rng.chance(1, 4);
                let out = self.corrupt_trace((tbl, id), out);
                Mop::R { tbl, id, lock, out }
            }
            2 => {
                self.next_tok += 1;
                if row.live {
                    row.trace.push(tok);
                }
                Mop::Ap { tbl, id, tok }
            }
            3 => {
                self.next_tok += 1;
                let attr = self.pick_attr();
                if row.live {
                    row.trace.push(tok);
                    row.attr = attr;
                }
                Mop::Mv { tbl, id, tok, attr }
            }
            4 => {
                self.next_tok += 1;
                let attr = self.pick_attr();
                let row = ws.entry((tbl, id)).or_default();
                if row.existed {
                    *failed = true; // unique violation
                } else {
                    *row = Row {
                        trace: vec![tok],
                        attr,
                        live: true,
                        existed: true,
                    };
                }
                Mop::Ins {
                    tbl,
                    id,
                    tok,
                    attr,
                    wbit: row_wbit(id),
                    grp: row_grp(id),
                }
            }
            5 => {
                self.next_tok += 1;
                if row.live {
                    row.trace.push(tok);
                    row.live = false;
                }
                Mop::Del { tbl, id, tok }
            }
            // Ids are never reused: no upsert of a deleted row (it would
            // insert a second incarnation); append instead, a no-op.
            6 if row.existed && !row.live => {
                self.next_tok += 1;
                Mop::Ap { tbl, id, tok }
            }
            6 => {
                self.next_tok += 1;
                let attr = self.pick_attr();
                // ADR 0010: an updating upsert keeps attr.
                if row.live {
                    row.trace.push(tok);
                } else {
                    *row = Row {
                        trace: vec![tok],
                        attr,
                        live: true,
                        existed: true,
                    };
                }
                let out = self.corrupt_trace((tbl, id), row.trace.clone());
                Mop::Ups {
                    tbl,
                    id,
                    tok,
                    attr,
                    wbit: row_wbit(id),
                    grp: row_grp(id),
                    out,
                }
            }
            7 => self.pred_read(ws, tbl),
            _ => self.agg(ws, tbl),
        }
    }

    /// A trace result, corrupted with the configured chance.
    fn corrupt_trace(&mut self, key: (u16, u64), good: Trace) -> Option<Trace> {
        if !self.rng.chance(self.p.corrupt, 1000) {
            return Some(good);
        }
        let seen = self.seen.get(&key).cloned().unwrap_or_default();
        match self.rng.below(4) {
            0 => None,
            1 if !seen.is_empty() => {
                let i = usize::try_from(self.rng.below(seen.len() as u64)).unwrap_or(0);
                seen.get(i).cloned()
            }
            2 if good.len() >= 2 => {
                let mut t = good;
                t.swap(0, 1);
                Some(t)
            }
            _ => {
                let mut t = good;
                t.pop();
                Some(t)
            }
        }
    }

    fn matching(ws: &BTreeMap<(u16, u64), Row>, tbl: u16, pred: &Pred) -> Vec<(u64, Row)> {
        ws.iter()
            .filter(|((t, id), r)| *t == tbl && r.live && pred.sat(r.attr, row_grp(*id)))
            .map(|((_, id), r)| (*id, r.clone()))
            .collect()
    }

    fn pred_read(&mut self, ws: &BTreeMap<(u16, u64), Row>, tbl: u16) -> Mop {
        let pred = self.pick_pred(false);
        let lock = self.rng.chance(1, 4);
        let mut rows: Vec<PredRow> = Self::matching(ws, tbl, &pred)
            .into_iter()
            .map(|(id, r)| PredRow {
                id,
                trace: r.trace,
                attr: r.attr,
            })
            .collect();
        let mut out = Some(());
        if self.rng.chance(self.p.corrupt, 1000) {
            match self.rng.below(4) {
                0 => out = None,
                1 => {
                    rows.pop();
                }
                2 => {
                    if let Some(r) = rows.first_mut() {
                        r.attr += 1;
                    }
                }
                _ => {
                    let id = 1 + self.rng.below(self.p.rows.max(1));
                    if let Some(r) = ws
                        .get(&(tbl, id))
                        .filter(|_| !rows.iter().any(|x| x.id == id))
                    {
                        rows.push(PredRow {
                            id,
                            trace: r.trace.clone(),
                            attr: r.attr,
                        });
                    }
                }
            }
        }
        Mop::Pr {
            tbl,
            pred,
            lock,
            out: out.map(|()| rows),
        }
    }

    fn agg(&mut self, ws: &BTreeMap<(u16, u64), Row>, tbl: u16) -> Mop {
        let pred = self.pick_pred(true);
        let m = Self::matching(ws, tbl, &pred);
        let count = self.rng.chance(1, 2);
        let mut value: u128 = if count {
            m.len() as u128
        } else {
            m.iter().map(|(id, _)| 1u128 << row_wbit(*id)).sum()
        };
        let mut out = Some(());
        if self.rng.chance(self.p.corrupt, 1000) {
            if self.rng.chance(1, 3) {
                out = None;
            } else {
                value += 1 + u128::from(self.rng.below(3));
            }
        }
        let func = if count { AggFn::Count } else { AggFn::Sum };
        Mop::Agg {
            tbl,
            pred,
            func,
            out: out.map(|()| value.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_well_formed() {
        let p = RandomParams::default();
        for seed in 0..200 {
            let a = random_history(seed, &p);
            assert_eq!(a, random_history(seed, &p));
            let mut toks = Vec::new();
            for op in a.ops.iter().filter(|o| o.kind == OpType::Invoke) {
                toks.extend(op.txn.iter().filter_map(Mop::written_token));
            }
            let n = toks.len();
            toks.sort_unstable();
            toks.dedup();
            assert_eq!(n, toks.len(), "tokens unique");
            assert!(a.ops.windows(2).all(|w| w[0].time <= w[1].time));
            // Format 2: every aggregate names a group, weights fit.
            for m in a.ops.iter().flat_map(|o| &o.txn) {
                match m {
                    Mop::Agg { pred, .. } => assert!(pred.grp.is_some()),
                    Mop::Ins { wbit, .. } | Mop::Ups { wbit, .. } => {
                        assert!(*wbit <= anomaly_history::MAX_WBIT);
                    }
                    _ => {}
                }
            }
        }
    }
}
