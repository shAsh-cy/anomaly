//! A static view of a history: transactions, rows, writes and observed
//! traces. Nothing here depends on a completion; everything a completion
//! chooses lives in `chain.rs`, `sites.rs` and `search.rs`.

use anomaly_history::io::History;
use anomaly_history::{Mop, OpType, Token, Trace};
use std::collections::BTreeMap;

/// Outcome of a transaction as recorded by the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    /// `ok`: committed.
    Ok,
    /// `fail`: definitely did not commit.
    Fail,
    /// `info`, or an invoke with no completion: may or may not have committed.
    Unknown,
}

/// One transaction: an invoke and its completion, if any.
#[derive(Debug, Clone)]
pub(crate) struct Txn {
    pub status: Status,
    pub process: u32,
    pub session: u32,
    pub invoke_index: u64,
    pub invoke_time: u64,
    /// Index and time of the completion; meaningful only when `status` is `Ok`.
    pub complete_index: u64,
    pub complete_time: u64,
    /// Micro-operations, with results taken from the completion when it has them.
    pub mops: Vec<Mop>,
}

/// Pair every invoke with the next completion of the same process.
///
/// A second invoke from a process with an outstanding invoke leaves the
/// first one without a completion (status `Unknown`). A completion with no
/// outstanding invoke is ignored.
pub(crate) fn transactions(h: &History) -> Vec<Txn> {
    let mut txns: Vec<Txn> = Vec::new();
    let mut pending: BTreeMap<u32, usize> = BTreeMap::new();
    for op in &h.ops {
        if op.kind == OpType::Invoke {
            pending.insert(op.process, txns.len());
            txns.push(Txn {
                status: Status::Unknown,
                process: op.process,
                session: op.session,
                invoke_index: op.index,
                invoke_time: op.time,
                complete_index: 0,
                complete_time: 0,
                mops: op.txn.clone(),
            });
            continue;
        }
        let Some(i) = pending.remove(&op.process) else {
            continue;
        };
        let Some(t) = txns.get_mut(i) else { continue };
        t.status = match op.kind {
            OpType::Ok => Status::Ok,
            OpType::Fail => Status::Fail,
            OpType::Info | OpType::Invoke => Status::Unknown,
        };
        t.complete_index = op.index;
        t.complete_time = op.time;
        // The completion carries the results. Use it only when it lists the
        // same number of micro-operations; otherwise keep the invocation.
        if op.txn.len() == t.mops.len() {
            t.mops.clone_from(&op.txn);
        }
    }
    txns
}

/// What a write micro-operation does to its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WKind {
    /// Insert: must be the first token of the row.
    Ins { attr: i64, wbit: u32, grp: i16 },
    /// Upsert: inserts when first, otherwise appends and sets `attr`.
    Ups { attr: i64, wbit: u32, grp: i16 },
    /// Append, `attr` unchanged.
    Ap,
    /// Append and set `attr`.
    Mv { attr: i64 },
    /// Delete: the tombstone, always the last token of the row.
    Del,
}

impl WKind {
    /// Whether the write is an update that does nothing on a missing row
    /// (`UPDATE` or `DELETE` by primary key matching no live row).
    pub fn may_be_noop(self) -> bool {
        matches!(self, WKind::Ap | WKind::Mv { .. } | WKind::Del)
    }
}

/// One write micro-operation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Write {
    pub txn: usize,
    pub mop: usize,
    pub row: usize,
    pub tok: Token,
    pub kind: WKind,
}

/// A trace observed by a read, before any completion is chosen.
#[derive(Debug, Clone)]
pub(crate) struct Observation {
    /// Reading transaction.
    pub txn: usize,
    pub row: usize,
    pub trace: Trace,
}

/// Static facts about a history.
#[derive(Debug, Clone)]
pub(crate) struct Facts {
    pub txns: Vec<Txn>,
    /// Every `(table, id)` mentioned anywhere, sorted.
    pub rows: Vec<(u16, u64)>,
    pub writes: Vec<Write>,
    pub by_token: BTreeMap<Token, usize>,
    /// Write ids per row, in transaction then micro-operation order.
    pub row_writes: Vec<Vec<usize>>,
    /// Non-empty traces observed per row (item reads, returned rows, upserts).
    pub observations: Vec<Observation>,
    /// Two write micro-operations carry the same token: the history breaks
    /// the unique-token assumption and no completion can explain it.
    pub duplicate_token: bool,
}

/// Key of the row touched by a micro-operation, if it names one id.
fn mop_row(m: &Mop) -> Option<(u16, u64)> {
    match m {
        Mop::R { tbl, id, .. }
        | Mop::Ap { tbl, id, .. }
        | Mop::Mv { tbl, id, .. }
        | Mop::Ins { tbl, id, .. }
        | Mop::Del { tbl, id, .. }
        | Mop::Ups { tbl, id, .. } => Some((*tbl, *id)),
        Mop::Pr { .. } | Mop::Agg { .. } => None,
    }
}

fn write_kind(m: &Mop) -> Option<WKind> {
    match *m {
        Mop::Ins {
            attr, wbit, grp, ..
        } => Some(WKind::Ins { attr, wbit, grp }),
        Mop::Ups {
            attr, wbit, grp, ..
        } => Some(WKind::Ups { attr, wbit, grp }),
        Mop::Ap { .. } => Some(WKind::Ap),
        Mop::Mv { attr, .. } => Some(WKind::Mv { attr }),
        Mop::Del { .. } => Some(WKind::Del),
        Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => None,
    }
}

impl Facts {
    pub fn new(h: &History) -> Facts {
        let txns = transactions(h);
        let mut keys: BTreeMap<(u16, u64), usize> = BTreeMap::new();
        for t in &txns {
            for m in &t.mops {
                if let Some(k) = mop_row(m) {
                    keys.insert(k, 0);
                }
                if let Mop::Pr {
                    tbl, out: Some(rs), ..
                } = m
                {
                    for r in rs {
                        keys.insert((*tbl, r.id), 0);
                    }
                }
            }
        }
        let rows: Vec<(u16, u64)> = keys.keys().copied().collect();
        for (i, k) in rows.iter().enumerate() {
            keys.insert(*k, i);
        }
        let mut f = Facts {
            txns,
            row_writes: vec![Vec::new(); rows.len()],
            rows,
            writes: Vec::new(),
            by_token: BTreeMap::new(),
            observations: Vec::new(),
            duplicate_token: false,
        };
        f.collect(&keys);
        f
    }

    fn collect(&mut self, keys: &BTreeMap<(u16, u64), usize>) {
        let txns = std::mem::take(&mut self.txns);
        for (ti, t) in txns.iter().enumerate() {
            for (mi, m) in t.mops.iter().enumerate() {
                let row = mop_row(m).and_then(|k| keys.get(&k).copied());
                if let (Some(row), Some(kind), Some(tok)) = (row, write_kind(m), m.written_token())
                {
                    let id = self.writes.len();
                    if self.by_token.insert(tok, id).is_some() {
                        self.duplicate_token = true;
                    }
                    self.writes.push(Write {
                        txn: ti,
                        mop: mi,
                        row,
                        tok,
                        kind,
                    });
                    if let Some(rw) = self.row_writes.get_mut(row) {
                        rw.push(id);
                    }
                }
                self.observe(ti, m, row, keys);
            }
        }
        self.txns = txns;
    }

    fn observe(
        &mut self,
        txn: usize,
        m: &Mop,
        row: Option<usize>,
        keys: &BTreeMap<(u16, u64), usize>,
    ) {
        let mut push = |row: usize, trace: &Trace| {
            if !trace.is_empty() {
                self.observations.push(Observation {
                    txn,
                    row,
                    trace: trace.clone(),
                });
            }
        };
        match (m, row) {
            (Mop::R { out: Some(t), .. } | Mop::Ups { out: Some(t), .. }, Some(row)) => {
                push(row, t);
            }
            (
                Mop::Pr {
                    tbl, out: Some(rs), ..
                },
                _,
            ) => {
                for r in rs {
                    if let Some(row) = keys.get(&(*tbl, r.id)) {
                        push(*row, &r.trace);
                    }
                }
            }
            _ => {}
        }
    }

    /// Row index of `(tbl, id)`.
    pub fn row_of(&self, tbl: u16, id: u64) -> Option<usize> {
        self.rows.binary_search(&(tbl, id)).ok()
    }

    /// Row indices of a table, in id order.
    pub fn table_rows(&self, tbl: u16) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&r| self.rows.get(r).is_some_and(|k| k.0 == tbl))
            .collect()
    }

    /// Write ids of transaction `txn` on `row`, in micro-operation order.
    pub fn own_writes(&self, txn: usize, row: usize) -> Vec<usize> {
        self.row_writes.get(row).map_or_else(Vec::new, |ws| {
            ws.iter()
                .copied()
                .filter(|&w| self.writes.get(w).is_some_and(|x| x.txn == txn))
                .collect()
        })
    }
}
