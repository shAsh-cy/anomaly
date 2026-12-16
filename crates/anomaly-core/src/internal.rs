//! Per-transaction pass: which writes certainly took effect, and `internal`
//! anomalies (a read inconsistent with the transaction's own prior writes).
//!
//! A SQL `UPDATE` of a missing row changes nothing, so an `ap`, `mv` or
//! `del` is only known to take effect when the transaction's own earlier
//! write of the row took effect and no other transaction may delete the
//! row. Having read the row live is not enough: below snapshot isolation
//! each statement may read any committed version, `absent` included.
//! `ins` and `ups` always take effect when committed.
//! Reads are only checked against own writes that certainly took effect.
//!
//! Other transactions' writes may land between a transaction's own write
//! and its later read of the row: read uncommitted admits such dirty
//! writes (ADR 0010; the update then reads an intermediate or uncommitted
//! version, which `G1b` and the cycle classes forbid from read committed
//! up). So a read must show the own tokens in order, not necessarily at
//! its end, and an own `attr` is only compared when no other transaction
//! moves the row.

use crate::findings::Findings;
use crate::store::{NONE, Store, mop_id};
use crate::text::pred_text;
use crate::txn::Txn;
use crate::versions::show_trace;
use anomaly_history::{Mop, NonCycle, Op, Pred, Token};

/// The transaction wrote the row.
const WROTE: u8 = 1;
/// One of its writes may not have taken effect: stop checking.
const UNCERTAIN: u8 = 2;
/// Its own delete took effect.
const GONE: u8 = 8;
/// It inserted the row, so the trace is exactly its own tokens.
const EXACT: u8 = 16;

#[derive(Debug, Default)]
struct RowState {
    row: u32,
    flags: u8,
    own: Vec<Token>,
    attr: Option<i64>,
}

impl RowState {
    fn has(&self, f: u8) -> bool {
        self.flags & f != 0
    }

    fn set(&mut self, f: u8, on: bool) {
        if on {
            self.flags |= f;
        } else {
            self.flags &= !f;
        }
    }

    fn checkable(&self) -> bool {
        self.has(WROTE) && !self.has(UNCERTAIN)
    }

    /// Why trace `t` contradicts own writes, if it does.
    fn contradiction(&self, t: &[Token]) -> Option<String> {
        if !self.checkable() {
            return None;
        }
        if self.has(GONE) {
            return (!t.is_empty()).then(|| "after its own delete".to_string());
        }
        if self.own.is_empty() {
            return None;
        }
        let ok = in_order(&self.own, t) && (!self.has(EXACT) || t.first() == self.own.first());
        (!ok).then(|| format!("after writing {}", show_trace(&self.own)))
    }
}

/// Whether `own` occurs in `t` in order (other tokens may sit between).
fn in_order(own: &[Token], t: &[Token]) -> bool {
    let mut rest = t.iter();
    own.iter().all(|o| rest.any(|x| x == o))
}

struct Walk<'a> {
    s: &'a mut Store,
    f: &'a mut Findings,
    txn: u32,
    check: bool,
    rows: Vec<RowState>,
    /// Tokens of the transaction's writes after the current one.
    later: Vec<Token>,
}

/// Run the pass over every included transaction.
pub(crate) fn run(ops: &[Op], txns: &[Txn], s: &mut Store, f: &mut Findings) {
    for (ti, t) in txns.iter().enumerate() {
        if !t.included {
            continue;
        }
        let mut w = Walk {
            s,
            f,
            txn: u32::try_from(ti).unwrap_or(NONE),
            check: t.committed(),
            rows: Vec::new(),
            later: Vec::new(),
        };
        let mops = t.mops(ops);
        for (mi, m) in mops.iter().enumerate() {
            w.later = mops
                .iter()
                .skip(mi + 1)
                .filter_map(Mop::written_token)
                .collect();
            w.mop(m, u16::try_from(mi).unwrap_or(u16::MAX));
        }
    }
}

impl Walk<'_> {
    fn state(&mut self, tbl: u16, id: u64) -> Option<usize> {
        let row = self.s.row_of(tbl, id)?;
        if let Some(i) = self.rows.iter().position(|r| r.row == row) {
            return Some(i);
        }
        self.rows.push(RowState {
            row,
            ..RowState::default()
        });
        Some(self.rows.len() - 1)
    }

    fn report(&mut self, tbl: u16, id: u64, what: &str, why: &str) {
        let detail = format!(
            "T{} read row {id} of table {tbl} as {what} {why}.",
            self.txn
        );
        self.f.add(NonCycle::Internal, vec![self.txn], detail);
    }

    fn read(&mut self, tbl: u16, id: u64, t: &[Token]) {
        // A token the transaction writes only later in program order: no
        // execution under any model lets a read see it (a future read).
        if self.check
            && let Some(tok) = t.iter().find(|x| self.later.contains(x))
        {
            let why = format!("holding token {tok}, which it writes only later");
            self.report(tbl, id, &show_trace(t), &why);
            return;
        }
        let Some(i) = self.state(tbl, id) else {
            return;
        };
        if self.check
            && let Some(why) = self.rows[i].contradiction(t)
        {
            self.report(tbl, id, &show_trace(t), &why);
        }
    }

    fn mop(&mut self, m: &Mop, mi: u16) {
        match m {
            Mop::R {
                tbl,
                id,
                out: Some(t),
                ..
            } => self.read(*tbl, *id, t),
            Mop::Pr {
                tbl,
                pred,
                out: Some(rows),
                ..
            } => {
                for r in rows {
                    self.read(*tbl, r.id, &r.trace);
                    self.returned_attr(*tbl, r.id, r.attr);
                }
                let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
                self.missing_own(*tbl, pred, &ids);
            }
            Mop::Ups {
                tbl, id, out, attr, ..
            } => {
                if let Some(t) = out
                    && let Some(i) = self.state(*tbl, *id)
                {
                    let prior = t.split_last().map_or(&t[..0], |(_, p)| p);
                    self.read(*tbl, *id, prior);
                    if t.len() == 1 {
                        self.rows[i].attr = Some(*attr);
                    }
                }
                self.write(m, mi);
            }
            Mop::Ins { .. } | Mop::Ap { .. } | Mop::Mv { .. } | Mop::Del { .. } => {
                self.write(m, mi);
            }
            _ => {}
        }
    }

    fn returned_attr(&mut self, tbl: u16, id: u64, attr: i64) {
        let Some(i) = self.state(tbl, id) else {
            return;
        };
        let foreign = self.foreign_mv(i);
        let st = &self.rows[i];
        if self.check
            && st.checkable()
            && !st.has(GONE)
            && !foreign
            && st.attr.is_some_and(|a| a != attr)
        {
            let why = format!(
                "with attr {attr} after setting it to {}",
                st.attr.unwrap_or(0)
            );
            self.report(tbl, id, "a predicate result", &why);
        }
    }

    /// A predicate read must return rows whose own visible version matches.
    fn missing_own(&mut self, tbl: u16, pred: &Pred, ids: &[u64]) {
        if !self.check {
            return;
        }
        let mut missing = Vec::new();
        for (i, st) in self.rows.iter().enumerate() {
            if self.foreign_mv(i) {
                continue;
            }
            let Some(r) = self.s.rows.get(st.row as usize) else {
                continue;
            };
            if r.tbl != tbl || ids.contains(&r.id) || !st.checkable() || st.has(GONE) {
                continue;
            }
            if let (Some(a), Some(g)) = (st.attr, r.grp)
                && pred.sat(a, g)
            {
                missing.push(r.id);
            }
        }
        for id in missing {
            let why = format!(
                "absent from a read of {} although its own write matches",
                pred_text(pred)
            );
            let detail = format!("T{} saw row {id} of table {tbl} {why}.", self.txn);
            self.f.add(NonCycle::Internal, vec![self.txn], detail);
        }
    }

    /// Whether another transaction moves the row of `rows[i]`: its `mv` may
    /// land after an own write and change `attr`.
    fn foreign_mv(&self, i: usize) -> bool {
        let Some(r) = self.s.rows.get(self.rows[i].row as usize) else {
            return true;
        };
        r.writes.iter().any(|&w| {
            self.s
                .writes
                .get(w as usize)
                .is_some_and(|w| w.txn != self.txn && w.kind == crate::store::WKind::Mv)
        })
    }

    fn write(&mut self, m: &Mop, mi: u16) {
        let (tbl, id) = (m.tbl(), mop_id(m));
        let Some(i) = self.state(tbl, id) else {
            return;
        };
        let other_del = self.s.other_del(self.rows[i].row, self.txn);
        let st = &mut self.rows[i];
        let tok = m.written_token().unwrap_or(0);
        let effective = match m {
            Mop::Ins { attr, .. } => {
                st.own.clear();
                st.set(EXACT, true);
                st.set(GONE, false);
                st.attr = Some(*attr);
                true
            }
            Mop::Ups { .. } => !st.has(GONE),
            Mop::Ap { .. } | Mop::Mv { .. } | Mop::Del { .. } => {
                !st.has(GONE) && !st.own.is_empty() && !other_del
            }
            _ => false,
        };
        st.set(WROTE, true);
        if !effective {
            st.set(UNCERTAIN, true);
            return;
        }
        st.own.push(tok);
        match m {
            Mop::Mv { attr, .. } => st.attr = Some(*attr),
            Mop::Del { .. } => st.set(GONE, true),
            _ => {}
        }
        self.mark_effective(tok, mi);
    }

    fn mark_effective(&mut self, tok: Token, mi: u16) {
        let Some(&w) = self.s.tok.get(&tok) else {
            return;
        };
        if let Some(w) = self.s.writes.get_mut(w as usize)
            && w.txn == self.txn
            && w.mop == mi
        {
            w.effective = true;
        }
    }
}
