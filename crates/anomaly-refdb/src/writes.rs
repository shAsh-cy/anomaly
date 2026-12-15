//! Write micro-operations and the per-statement dispatcher.

use crate::config::Endpoint;
use crate::engine::Engine;
use crate::level::{WriteRule, policy};
use crate::lockplan::is_locking;
use crate::store::{Row, RowKey, TxnId, Version};
use crate::truth::VersionTruth;
use crate::txn::TxnError;
use crate::view::View;
use anomaly_history::{Mop, Token, Trace};

/// How an update changes a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Append,
    Move(i64),
    Delete,
}

/// A new row's fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NewRow {
    tbl: u16,
    id: u64,
    tok: Token,
    attr: i64,
    wbit: u32,
    grp: i16,
}

fn live(row: &Row, i: Option<usize>) -> Option<usize> {
    i.filter(|&i| row.versions.get(i).is_some_and(|v| !v.dead))
}

impl Engine {
    /// Run micro-operation number `mi` of `t`; returns it with its result.
    pub(crate) fn exec(&mut self, t: TxnId, mi: usize, mop: &Mop) -> Result<Mop, TxnError> {
        let ep = self.txns[t as usize].endpoint;
        if matches!(ep, Endpoint::Replica(_)) && (mop.written_token().is_some() || is_locking(mop))
        {
            return Err(TxnError::ReadOnlyReplica);
        }
        if !matches!(ep, Endpoint::Replica(_)) {
            let reqs = self.lock_plan(Some(t), ep, mop, self.clock);
            self.locks.acquire(t, reqs);
        }
        self.fix_view(t);
        let mut m = mop.clone();
        match &mut m {
            Mop::R {
                tbl, id, lock, out, ..
            } => *out = Some(self.read_item(t, mi, *tbl, *id, *lock)?),
            Mop::Pr {
                tbl,
                pred,
                lock,
                out,
                ..
            } => *out = Some(self.read_pred(t, mi, *tbl, *pred, *lock)?),
            Mop::Agg {
                tbl,
                pred,
                func,
                out,
                ..
            } => *out = Some(self.read_agg(t, mi, *tbl, *pred, *func)?),
            Mop::Ups {
                tbl,
                id,
                tok,
                attr,
                wbit,
                grp,
                out,
            } => {
                let n = NewRow {
                    tbl: *tbl,
                    id: *id,
                    tok: *tok,
                    attr: *attr,
                    wbit: *wbit,
                    grp: *grp,
                };
                *out = Some(self.upsert(t, n)?);
            }
            Mop::Ap { tbl, id, tok } => self.update(t, *tbl, *id, *tok, Change::Append)?,
            Mop::Mv { tbl, id, tok, attr } => {
                self.update(t, *tbl, *id, *tok, Change::Move(*attr))?;
            }
            Mop::Del { tbl, id, tok } => self.update(t, *tbl, *id, *tok, Change::Delete)?,
            Mop::Ins {
                tbl,
                id,
                tok,
                attr,
                wbit,
                grp,
            } => {
                let n = NewRow {
                    tbl: *tbl,
                    id: *id,
                    tok: *tok,
                    attr: *attr,
                    wbit: *wbit,
                    grp: *grp,
                };
                self.insert(t, n)?;
            }
        }
        Ok(m)
    }

    /// The version a write of `t` applies to, or `None` when the row is not
    /// there for it (the write then affects nothing).
    fn write_base(&self, t: TxnId, row: &Row) -> Result<Option<usize>, TxnError> {
        if self.dirty_writes {
            return self.dirty_base(t, row);
        }
        let latest = row.latest_committed(t);
        match policy(self.level).writes() {
            WriteRule::LatestCommitted => Ok(live(row, latest)),
            WriteRule::FirstCommitterWins => {
                let view = self.write_snapshot(t);
                let snap = row.last_where(|v| self.sees(v, view, t));
                let Some(s) = live(row, snap) else {
                    return Ok(None);
                };
                if latest == Some(s) {
                    Ok(Some(s))
                } else if self.hooks.first_committer_wins() {
                    Err(TxnError::SerializationFailure)
                } else {
                    Ok(live(row, latest))
                }
            }
        }
    }

    fn update(
        &mut self,
        t: TxnId,
        tbl: u16,
        id: u64,
        tok: Token,
        ch: Change,
    ) -> Result<(), TxnError> {
        let mut targets = Vec::new();
        for (k, row) in self.store.rows_of(tbl, id) {
            if let Some(b) = self.write_base(t, row)? {
                targets.push((k, b));
            }
        }
        for (k, b) in targets {
            self.install(t, k, b, tok, ch)?;
        }
        Ok(())
    }

    /// Write a new version of row `k` over version `base`.
    fn install(
        &mut self,
        t: TxnId,
        k: RowKey,
        base: usize,
        tok: Token,
        ch: Change,
    ) -> Result<Trace, TxnError> {
        let Some(b) = self
            .store
            .row(k)
            .and_then(|r| r.versions.get(base))
            .cloned()
        else {
            return Ok(Vec::new());
        };
        let mut trace = b.trace.clone();
        trace.push(tok);
        let (attr, dead) = match ch {
            Change::Append => (b.attr, false),
            Change::Move(a) => (a, false),
            Change::Delete => (b.attr, true),
        };
        let mut touch = vec![(b.attr, b.grp)];
        if !dead {
            touch.push((attr, b.grp));
        }
        self.rw_from_write(t, k.tbl, k.id, &touch)?;
        let v = Version {
            tok,
            trace: trace.clone(),
            attr,
            wbit: b.wbit,
            grp: b.grp,
            dead,
            writer: t,
            created: self.clock,
            index_attr: b.attr,
            visible_from: None,
        };
        self.note_version(k, &v, Some(b.tok));
        if let Some(row) = self.store.row_mut(k) {
            row.versions.push(v);
        }
        Ok(trace)
    }

    fn note_version(&mut self, k: RowKey, v: &Version, prev: Option<Token>) {
        self.rec.truth.versions.insert(
            v.tok,
            VersionTruth {
                row: k,
                writer: v.writer,
                prev,
                attr: v.attr,
                grp: v.grp,
                dead: v.dead,
                created: v.created,
                visible_from: None,
            },
        );
        if let Some(x) = self.txns.get_mut(v.writer as usize)
            && !x.written.contains(&k)
        {
            x.written.push(k);
        }
    }

    fn insert(&mut self, t: TxnId, n: NewRow) -> Result<(), TxnError> {
        let dirty = self.dirty_writes;
        let taken = self.store.rows_of(n.tbl, n.id).any(|(_, row)| {
            if dirty {
                Engine::dirty_live(row)
            } else {
                live(row, row.latest_committed(t)).is_some()
            }
        });
        if taken {
            return Err(TxnError::UniqueViolation);
        }
        self.insert_unchecked(t, n).map(|_| ())
    }

    fn insert_unchecked(&mut self, t: TxnId, n: NewRow) -> Result<Trace, TxnError> {
        self.rw_from_write(t, n.tbl, n.id, &[(n.attr, n.grp)])?;
        let v = Version {
            tok: n.tok,
            trace: vec![n.tok],
            attr: n.attr,
            wbit: n.wbit,
            grp: n.grp,
            dead: false,
            writer: t,
            created: self.clock,
            index_attr: n.attr,
            visible_from: None,
        };
        let k = self.store.insert_row(n.tbl, n.id, v.clone());
        self.note_version(k, &v, None);
        Ok(vec![n.tok])
    }

    /// `INSERT ... ON CONFLICT (id) DO UPDATE` appending the token. The
    /// uniqueness check reads the latest committed version (hook P5:
    /// the statement snapshot).
    fn upsert(&mut self, t: TxnId, n: NewRow) -> Result<Trace, TxnError> {
        let check = if self.dirty_writes {
            View::Dirty
        } else if self.hooks.upsert_checks_snapshot() {
            self.plain_view(Some(t), self.txns[t as usize].endpoint, self.clock)
        } else {
            View::Committed
        };
        let Some(k) = self.first_live(t, n.tbl, n.id, check) else {
            return self.insert_unchecked(t, n);
        };
        let Some(row) = self.store.row(k) else {
            return self.insert_unchecked(t, n);
        };
        let base = match policy(self.level).writes() {
            _ if self.dirty_writes => self.dirty_base(t, row)?,
            WriteRule::LatestCommitted => live(row, row.latest_committed(t)),
            WriteRule::FirstCommitterWins => {
                let latest = live(row, row.latest_committed(t));
                let view = self.write_snapshot(t);
                let snap = row.last_where(|v| self.sees(v, view, t));
                if snap != latest && self.hooks.first_committer_wins() {
                    return Err(TxnError::SerializationFailure);
                }
                latest
            }
        };
        match base {
            Some(b) => self.install(t, k, b, n.tok, Change::Append),
            None => self.insert_unchecked(t, n),
        }
    }
}
