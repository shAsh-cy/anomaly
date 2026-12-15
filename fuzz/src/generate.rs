//! A small structured history decoded from fuzzer bytes.
//!
//! The bytes drive a serial simulation of a two-table database, the same
//! shape as `anomaly_oracle_brute::random`: each transaction runs against
//! a private copy of the committed state, so recorded results are mostly
//! plausible, and the bytes then decide which results to corrupt (stale,
//! dirty, truncated, reordered or unknown), which outcome the transaction
//! gets (`ok`, `fail`, `info` or no completion) and whether a transaction
//! that did not commit was applied anyway. Every micro-operation kind is
//! reachable. The history stays within the spec's preconditions: tokens
//! are unique, `wbit` and `grp` are fixed per row, ids are never reused.
//!
//! Bounds: at most 12 transactions, 4 micro-operations each, 2 tables,
//! rows 1 to 4, `attr` 0 to 3.

use anomaly_history::io::History;
use anomaly_history::{AggFn, Family, Header, Mop, Op, OpType, Pred, PredRow, Token, Trace};
use arbitrary::{Result, Unstructured};
use std::collections::BTreeMap;

/// Most transactions.
pub const MAX_TXNS: u32 = 12;
/// Most micro-operations per transaction.
pub const MAX_MOPS: u32 = 4;
/// Tables.
pub const TABLES: u16 = 2;
/// Row ids are `1..=ROWS`.
pub const ROWS: u64 = 4;
/// Largest `attr`.
pub const MAX_ATTR: i64 = 3;

#[derive(Debug, Clone, Default)]
struct Row {
    trace: Trace,
    attr: i64,
    live: bool,
    existed: bool,
}

type Db = BTreeMap<(u16, u64), Row>;

struct Gen<'a, 'b> {
    u: &'a mut Unstructured<'b>,
    db: Db,
    /// Every trace a row has had in any transaction, applied or not.
    seen: BTreeMap<(u16, u64), Vec<Trace>>,
    next_tok: Token,
}

/// Distinct within a group for every id in `1..=ROWS`, at most `MAX_WBIT`
/// (format 2).
fn row_wbit(id: u64) -> u32 {
    u32::try_from(id % u64::from(anomaly_history::MAX_WBIT + 1)).unwrap_or(0)
}

fn row_grp(id: u64) -> i16 {
    i16::try_from(id % 2).unwrap_or(0)
}

/// Decode a history from the fuzzer's bytes. Short input gives a short
/// history (`Unstructured` yields the smallest choice once data runs out).
pub fn history(u: &mut Unstructured<'_>) -> Result<History> {
    let families = [Family::A, Family::B, Family::C, Family::D, Family::E];
    let workload = *u.choose(&families)?;
    let indexed = if u.arbitrary()? {
        vec!["t0".to_string()]
    } else {
        Vec::new()
    };
    let n = u.int_in_range(1..=MAX_TXNS)?;
    let mut g = Gen {
        u,
        db: Db::new(),
        seen: BTreeMap::new(),
        next_tok: 1,
    };
    let mut txns = Vec::new();
    for _ in 0..n {
        txns.push(g.txn()?);
    }
    let ops = layout(g.u, txns)?;
    Ok(History {
        header: Header {
            v: anomaly_history::HISTORY_VERSION,
            workload,
            tables: (0..TABLES).map(|i| format!("t{i}")).collect(),
            indexed,
            target: "fuzz".into(),
            seed: 0,
            profile: None,
        },
        ops,
    })
}

impl Gen<'_, '_> {
    fn attr(&mut self) -> Result<i64> {
        self.u.int_in_range(0..=MAX_ATTR)
    }

    /// A predicate; aggregates (`in_grp`) always name a group (format 2).
    fn pred(&mut self, in_grp: bool) -> Result<Pred> {
        let a = self.attr()?;
        let b = self.attr()?;
        let grp = if in_grp || self.u.ratio(1, 4)? {
            Some(*self.u.choose(&[0i16, 1])?)
        } else {
            None
        };
        Ok(match self.u.int_in_range(0..=3u8)? {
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
            2 => Pred {
                lo: None,
                hi: None,
                grp,
            },
            _ => Pred {
                lo: Some(a.min(b)),
                hi: Some(a.max(b)),
                grp,
            },
        })
    }

    fn tok(&mut self) -> Token {
        let t = self.next_tok;
        self.next_tok += 1;
        t
    }

    /// One transaction: outcome and micro-operations with their results.
    fn txn(&mut self) -> Result<(OpType, Vec<Mop>)> {
        let mut ws = self.db.clone();
        let mut failed = false;
        let mut mops = Vec::new();
        for _ in 0..self.u.int_in_range(1..=MAX_MOPS)? {
            let tbl = self.u.int_in_range(0..=TABLES - 1)?;
            let id = self.u.int_in_range(1..=ROWS)?;
            mops.push(self.mop(&mut ws, tbl, id, &mut failed)?);
        }
        let roll = self.u.int_in_range(0..=19u8)?;
        let kind = match roll {
            _ if failed => OpType::Fail,
            0..=2 => OpType::Fail,
            3..=5 => OpType::Info,
            6..=7 => OpType::Invoke,
            _ => OpType::Ok,
        };
        for (k, row) in &ws {
            self.seen.entry(*k).or_default().push(row.trace.clone());
        }
        let applies = match kind {
            OpType::Ok => true,
            OpType::Fail => false,
            OpType::Info | OpType::Invoke => self.u.arbitrary()?,
        };
        if applies {
            self.db = ws;
        }
        Ok((kind, mops))
    }

    fn mop(&mut self, ws: &mut Db, tbl: u16, id: u64, failed: &mut bool) -> Result<Mop> {
        let choice = self.u.int_in_range(0..=8u8)?;
        let row = ws.entry((tbl, id)).or_default();
        Ok(match choice {
            0 | 1 => {
                let good = if row.live {
                    row.trace.clone()
                } else {
                    Vec::new()
                };
                let lock = self.u.ratio(1, 4)?;
                let out = self.result((tbl, id), good)?;
                Mop::R { tbl, id, lock, out }
            }
            2 | 3 => {
                let tok = self.tok();
                let attr = self.attr()?;
                let row = ws.entry((tbl, id)).or_default();
                if row.live {
                    row.trace.push(tok);
                }
                if choice == 2 {
                    Mop::Ap { tbl, id, tok }
                } else {
                    if row.live {
                        row.attr = attr;
                    }
                    Mop::Mv { tbl, id, tok, attr }
                }
            }
            4 => {
                let tok = self.tok();
                let attr = self.attr()?;
                let row = ws.entry((tbl, id)).or_default();
                if row.existed {
                    *failed = true;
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
                let tok = self.tok();
                if row.live {
                    row.trace.push(tok);
                    row.live = false;
                }
                Mop::Del { tbl, id, tok }
            }
            6 => self.upsert(ws, tbl, id)?,
            7 => self.pred_read(ws, tbl)?,
            _ => self.agg(ws, tbl)?,
        })
    }

    fn upsert(&mut self, ws: &mut Db, tbl: u16, id: u64) -> Result<Mop> {
        let tok = self.tok();
        let attr = self.attr()?;
        let row = ws.entry((tbl, id)).or_default();
        // Ids are never reused: a deleted row gets an append (a no-op).
        if row.existed && !row.live {
            return Ok(Mop::Ap { tbl, id, tok });
        }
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
        let good = row.trace.clone();
        let out = self.result((tbl, id), good)?;
        Ok(Mop::Ups {
            tbl,
            id,
            tok,
            attr,
            wbit: row_wbit(id),
            grp: row_grp(id),
            out,
        })
    }

    /// A trace result: usually the simulated one, sometimes corrupted.
    fn result(&mut self, key: (u16, u64), good: Trace) -> Result<Option<Trace>> {
        if !self.u.ratio(1, 5)? {
            return Ok(Some(good));
        }
        let seen = self.seen.get(&key).cloned().unwrap_or_default();
        Ok(match self.u.int_in_range(0..=4u8)? {
            0 => None,
            1 if !seen.is_empty() => Some(self.u.choose(&seen)?.clone()),
            2 if good.len() >= 2 => {
                let mut t = good;
                t.swap(0, 1);
                Some(t)
            }
            3 if self.next_tok > 1 => {
                let mut t = good;
                t.push(self.u.int_in_range(1..=self.next_tok - 1)?);
                Some(t)
            }
            _ => {
                let mut t = good;
                t.pop();
                Some(t)
            }
        })
    }

    fn matching(ws: &Db, tbl: u16, pred: &Pred) -> Vec<(u64, Row)> {
        ws.iter()
            .filter(|((t, id), r)| *t == tbl && r.live && pred.sat(r.attr, row_grp(*id)))
            .map(|((_, id), r)| (*id, r.clone()))
            .collect()
    }

    fn pred_read(&mut self, ws: &Db, tbl: u16) -> Result<Mop> {
        let pred = self.pred(false)?;
        let lock = self.u.ratio(1, 4)?;
        let mut rows: Vec<PredRow> = Self::matching(ws, tbl, &pred)
            .into_iter()
            .map(|(id, r)| PredRow {
                id,
                trace: r.trace,
                attr: r.attr,
            })
            .collect();
        let mut known = true;
        if self.u.ratio(1, 5)? {
            match self.u.int_in_range(0..=4u8)? {
                0 => known = false,
                1 => {
                    rows.pop();
                }
                2 => {
                    if let Some(r) = rows.first_mut() {
                        r.attr += 1;
                    }
                }
                3 => {
                    if let Some(r) = rows.first_mut() {
                        let seen = self.seen.get(&(tbl, r.id)).cloned().unwrap_or_default();
                        if !seen.is_empty() {
                            r.trace.clone_from(self.u.choose(&seen)?);
                        }
                    }
                }
                _ => {
                    let id = self.u.int_in_range(1..=ROWS)?;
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
        Ok(Mop::Pr {
            tbl,
            pred,
            lock,
            out: known.then_some(rows),
        })
    }

    fn agg(&mut self, ws: &Db, tbl: u16) -> Result<Mop> {
        let pred = self.pred(true)?;
        let m = Self::matching(ws, tbl, &pred);
        let count: bool = self.u.arbitrary()?;
        let mut value: u128 = if count {
            m.len() as u128
        } else {
            m.iter().map(|(id, _)| 1u128 << row_wbit(*id)).sum()
        };
        let mut known = true;
        if self.u.ratio(1, 5)? {
            if self.u.ratio(1, 3)? {
                known = false;
            } else {
                value += u128::from(self.u.int_in_range(1..=3u8)?);
            }
        }
        Ok(Mop::Agg {
            tbl,
            pred,
            func: if count { AggFn::Count } else { AggFn::Sum },
            out: known.then(|| value.to_string()),
        })
    }
}

fn strip(m: &Mop) -> Mop {
    let mut m = m.clone();
    match &mut m {
        Mop::R { out, .. } | Mop::Ups { out, .. } => *out = None,
        Mop::Pr { out, .. } => *out = None,
        Mop::Agg { out, .. } => *out = None,
        Mop::Ap { .. } | Mop::Mv { .. } | Mop::Ins { .. } | Mop::Del { .. } => {}
    }
    m
}

/// Lay transactions out as operations. Transaction `i` is invoked at time
/// `10 i` and completes 5, 15, 25 or 35 later, so windows overlap. A busy
/// process is replaced by a fresh one; an invoke without completion keeps
/// its process busy for ever.
fn layout(u: &mut Unstructured<'_>, txns: Vec<(OpType, Vec<Mop>)>) -> Result<Vec<Op>> {
    let mut events: Vec<(u64, u8, Op)> = Vec::new();
    let mut busy_until: BTreeMap<u32, u64> = BTreeMap::new();
    let mut fresh = 3u32;
    for (i, (kind, mops)) in (0u64..).zip(txns) {
        let start = 10 * i;
        let end = start + 5 + 10 * u.int_in_range(0..=3u64)?;
        let mut process = u.int_in_range(0..=2u32)?;
        if busy_until.get(&process).is_some_and(|&t| t >= start) {
            process = fresh;
            fresh += 1;
        }
        let session = u.int_in_range(0..=1u32)?;
        let op = |kind: OpType, time: u64, txn: Vec<Mop>| Op {
            index: 0,
            process,
            session,
            kind,
            time,
            txn,
            endpoint: None,
            error: None,
        };
        events.push((
            start,
            0,
            op(OpType::Invoke, start, mops.iter().map(strip).collect()),
        ));
        if kind == OpType::Invoke {
            busy_until.insert(process, u64::MAX);
            continue;
        }
        busy_until.insert(process, end);
        let mops = if kind == OpType::Ok {
            mops
        } else {
            mops.iter().map(strip).collect()
        };
        events.push((end, 1, op(kind, end, mops)));
    }
    events.sort_by_key(|e| (e.0, e.1));
    Ok(events
        .into_iter()
        .zip(0u64..)
        .map(|((_, _, mut op), index)| {
            op.index = index;
            op
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_within_bounds_and_round_trips() {
        let mut kinds = std::collections::BTreeSet::new();
        for seed in 0u32..2000 {
            let bytes: Vec<u8> = (0..512u32)
                .map(|i| {
                    (i.wrapping_mul(2_654_435_761).wrapping_add(seed * 97) >> 13).to_le_bytes()[0]
                })
                .collect();
            let h = history(&mut Unstructured::new(&bytes)).unwrap();
            let invokes = h.ops.iter().filter(|o| o.kind == OpType::Invoke).count();
            assert!(invokes >= 1 && invokes <= MAX_TXNS as usize);
            for op in &h.ops {
                assert!(op.txn.len() <= MAX_MOPS as usize);
                kinds.insert(format!("{:?}", op.kind));
                for m in &op.txn {
                    assert!(m.tbl() < TABLES);
                    let name = format!("{m:?}");
                    kinds.insert(name.split([' ', '{']).next().unwrap().to_string());
                }
            }
            let text = anomaly_history::io::write_history(&h);
            let back =
                anomaly_history::io::read_history(&text, &anomaly_history::io::Limits::default())
                    .unwrap();
            assert_eq!(back, h);
        }
        for k in [
            "R", "Ap", "Mv", "Ins", "Del", "Pr", "Agg", "Ups", "Ok", "Fail", "Info",
        ] {
            assert!(kinds.contains(k), "{k} never generated: {kinds:?}");
        }
    }
}
