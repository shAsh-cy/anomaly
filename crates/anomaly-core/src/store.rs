//! Interned rows, the write arena and committed read observations.

use crate::txn::{Status, Txn};
use anomaly_history::{Mop, Op, Token};
use rustc_hash::FxHashMap;

/// Marker for "no index".
pub(crate) const NONE: u32 = u32::MAX;

/// Kind of a write micro-operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WKind {
    Ins,
    Ap,
    Mv,
    Del,
    Ups,
}

/// One write micro-operation.
#[derive(Debug, Clone)]
pub(crate) struct Write {
    pub(crate) txn: u32,
    pub(crate) row: u32,
    /// Index of the micro-operation within its transaction.
    pub(crate) mop: u16,
    pub(crate) kind: WKind,
    pub(crate) tok: Token,
    /// `attr` set by `ins`, `mv` or an inserting `ups`.
    pub(crate) attr: i64,
    pub(crate) wbit: u32,
    pub(crate) grp: i16,
    /// The transaction's last write to this row.
    pub(crate) is_final: bool,
    /// Known to have created a version (set by the internal pass).
    pub(crate) effective: bool,
    /// Position in the row's version chain (1-based), or `NONE`.
    pub(crate) pos: u32,
}

/// Where a committed read's trace lives in the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TraceRef {
    /// Position of the operation in `History::ops`.
    pub(crate) pos: u32,
    /// Micro-operation index.
    pub(crate) mop: u16,
    /// Returned-row index for predicate reads, else `NONE`.
    pub(crate) sub: u32,
}

impl TraceRef {
    /// The referenced trace; empty if the reference is stale.
    pub(crate) fn get(self, ops: &[Op]) -> &[Token] {
        let mop = ops
            .get(self.pos as usize)
            .and_then(|o| o.txn.get(usize::from(self.mop)));
        match mop {
            Some(Mop::R { out: Some(t), .. } | Mop::Ups { out: Some(t), .. }) => t,
            Some(Mop::Pr {
                out: Some(rows), ..
            }) => rows
                .get(self.sub as usize)
                .map_or(&[], |r| r.trace.as_slice()),
            _ => &[],
        }
    }
}

/// A row (table, primary key) and everything known about its versions.
#[derive(Debug, Clone, Default)]
pub(crate) struct Row {
    pub(crate) tbl: u16,
    pub(crate) id: u64,
    /// Write indices on this row, in history order.
    pub(crate) writes: Vec<u32>,
    /// Tokens of the longest observed trace (or the unobserved insert).
    pub(crate) chain: Vec<Token>,
    /// Order or lifecycle problem: no edges are derived for this row.
    pub(crate) broken: bool,
    /// `attr` of version k (0 is `absent`).
    pub(crate) attrs: Vec<Option<i64>>,
    pub(crate) grp: Option<i16>,
    pub(crate) wbit: Option<u32>,
    /// Deletes on this row that may have committed.
    pub(crate) dels: u32,
    /// Transaction of the first such delete.
    pub(crate) del_txn: u32,
    /// Writes that may have committed and whose tokens were never observed.
    pub(crate) tail: Vec<u32>,
}

/// Rows, writes and committed read observations.
#[derive(Debug, Default)]
pub(crate) struct Store {
    pub(crate) rows: Vec<Row>,
    pub(crate) row_ix: FxHashMap<(u16, u64), u32>,
    pub(crate) writes: Vec<Write>,
    /// Token to write index; `NONE` when two writes share a token.
    pub(crate) tok: FxHashMap<Token, u32>,
    /// Committed reads: row, trace, reading transaction.
    pub(crate) reads: Vec<(u32, TraceRef, u32)>,
}

impl Store {
    pub(crate) fn intern(&mut self, tbl: u16, id: u64) -> u32 {
        let next = u32::try_from(self.rows.len()).unwrap_or(NONE);
        *self.row_ix.entry((tbl, id)).or_insert_with(|| {
            self.rows.push(Row {
                tbl,
                id,
                ..Row::default()
            });
            next
        })
    }

    pub(crate) fn row_of(&self, tbl: u16, id: u64) -> Option<u32> {
        self.row_ix.get(&(tbl, id)).copied()
    }

    /// The write of `tok` on `row`, if unambiguous.
    pub(crate) fn writer(&self, row: u32, tok: Token) -> Option<&Write> {
        let w = *self.tok.get(&tok)?;
        let w = self.writes.get(w as usize)?;
        (w.row == row).then_some(w)
    }

    /// Whether a transaction other than `txn` may have deleted `row`.
    pub(crate) fn other_del(&self, row: u32, txn: u32) -> bool {
        self.rows
            .get(row as usize)
            .is_some_and(|r| r.dels > 1 || (r.dels == 1 && r.del_txn != txn))
    }

    /// Writer of version `k` (1-based chain position) of `row`.
    pub(crate) fn version_writer(&self, row: u32, k: usize) -> Option<&Write> {
        let r = self.rows.get(row as usize)?;
        let tok = *r.chain.get(k.checked_sub(1)?)?;
        self.writer(row, tok)
    }

    /// Collect writes and committed reads.
    pub(crate) fn build(ops: &[Op], txns: &[Txn]) -> Store {
        let mut s = Store::default();
        for (ti, t) in txns.iter().enumerate() {
            let ti = u32::try_from(ti).unwrap_or(NONE);
            s.collect_txn(ops, t, ti);
        }
        s
    }

    fn collect_txn(&mut self, ops: &[Op], t: &Txn, ti: u32) {
        let first_write = self.writes.len();
        for (mi, m) in t.mops(ops).iter().enumerate() {
            let mi16 = u16::try_from(mi).unwrap_or(u16::MAX);
            if let Some(w) = self.write_of(m, ti, mi16) {
                self.push_write(w);
            }
            if t.committed() {
                self.collect_read(m, t.body_pos, mi16, ti);
            }
        }
        // Mark each transaction's final write per row.
        let mut seen: rustc_hash::FxHashSet<u32> = rustc_hash::FxHashSet::default();
        for w in self.writes[first_write..].iter_mut().rev() {
            w.is_final = seen.insert(w.row);
        }
        if t.status == Status::Fail {
            return;
        }
        for w in &self.writes[first_write..] {
            if w.kind == WKind::Del
                && let Some(r) = self.rows.get_mut(w.row as usize)
            {
                if r.dels == 0 {
                    r.del_txn = w.txn;
                }
                r.dels += 1;
            }
        }
    }

    fn write_of(&mut self, m: &Mop, txn: u32, mop: u16) -> Option<Write> {
        let (kind, tok, attr, wbit, grp) = match *m {
            Mop::Ins {
                tok,
                attr,
                wbit,
                grp,
                ..
            } => (WKind::Ins, tok, attr, wbit, grp),
            Mop::Ap { tok, .. } => (WKind::Ap, tok, 0, 0, 0),
            Mop::Mv { tok, attr, .. } => (WKind::Mv, tok, attr, 0, 0),
            Mop::Del { tok, .. } => (WKind::Del, tok, 0, 0, 0),
            Mop::Ups {
                tok,
                attr,
                wbit,
                grp,
                ..
            } => (WKind::Ups, tok, attr, wbit, grp),
            Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => return None,
        };
        let row = self.intern(m.tbl(), mop_id(m));
        Some(Write {
            txn,
            row,
            mop,
            kind,
            tok,
            attr,
            wbit,
            grp,
            is_final: false,
            effective: false,
            pos: NONE,
        })
    }

    fn push_write(&mut self, w: Write) {
        let idx = u32::try_from(self.writes.len()).unwrap_or(NONE);
        self.tok
            .entry(w.tok)
            .and_modify(|e| *e = NONE)
            .or_insert(idx);
        if let Some(r) = self.rows.get_mut(w.row as usize) {
            r.writes.push(idx);
        }
        self.writes.push(w);
    }

    fn collect_read(&mut self, m: &Mop, pos: usize, mop: u16, txn: u32) {
        let pos = u32::try_from(pos).unwrap_or(NONE);
        let one = TraceRef {
            pos,
            mop,
            sub: NONE,
        };
        match m {
            Mop::R {
                tbl,
                id,
                out: Some(_),
                ..
            }
            | Mop::Ups {
                tbl,
                id,
                out: Some(_),
                ..
            } => {
                let row = self.intern(*tbl, *id);
                self.reads.push((row, one, txn));
            }
            Mop::Pr {
                tbl,
                out: Some(rows),
                ..
            } => {
                for (i, pr) in rows.iter().enumerate() {
                    let row = self.intern(*tbl, pr.id);
                    let sub = u32::try_from(i).unwrap_or(NONE);
                    self.reads.push((row, TraceRef { pos, mop, sub }, txn));
                }
            }
            _ => {}
        }
    }
}

/// Primary key of a row micro-operation (0 for predicate operations).
pub(crate) fn mop_id(m: &Mop) -> u64 {
    match m {
        Mop::R { id, .. }
        | Mop::Ap { id, .. }
        | Mop::Mv { id, .. }
        | Mop::Ins { id, .. }
        | Mop::Del { id, .. }
        | Mop::Ups { id, .. } => *id,
        Mop::Pr { .. } | Mop::Agg { .. } => 0,
    }
}
