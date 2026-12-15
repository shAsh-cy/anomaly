//! Dirty writes at read-uncommitted ([`crate::EngineConfig::dirty_writes`]):
//! a write applies to the latest version present, whoever wrote it and
//! whether or not that writer has committed. A write that would close a
//! cycle of write-write dependencies aborts the writer, so the committed
//! transactions never form `G0`.

use crate::engine::Engine;
use crate::store::{Row, TxnId};
use crate::txn::TxnError;
use std::collections::{BTreeMap, BTreeSet};

impl Engine {
    /// The version a dirty write of `t` applies to: the row's latest
    /// version, or `None` when that is a tombstone.
    pub(crate) fn dirty_base(&self, t: TxnId, row: &Row) -> Result<Option<usize>, TxnError> {
        let Some(i) = row.versions.len().checked_sub(1) else {
            return Ok(None);
        };
        let Some(v) = row.versions.get(i) else {
            return Ok(None);
        };
        if v.dead {
            return Ok(None);
        }
        if v.writer != t && self.ww_reaches(t, v.writer) {
            return Err(TxnError::SerializationFailure);
        }
        Ok(Some(i))
    }

    /// Whether the latest version of `row` is live (any writer).
    pub(crate) fn dirty_live(row: &Row) -> bool {
        row.versions.last().is_some_and(|v| !v.dead)
    }

    /// Whether `to` is reachable from `from` over write-write edges: each
    /// version of a row follows the previous one, and aborted versions
    /// are already gone from the store.
    fn ww_reaches(&self, from: TxnId, to: TxnId) -> bool {
        let mut succ: BTreeMap<TxnId, BTreeSet<TxnId>> = BTreeMap::new();
        for (_, row) in self.store.all() {
            for w in row.versions.windows(2) {
                if w[0].writer != w[1].writer {
                    succ.entry(w[0].writer).or_default().insert(w[1].writer);
                }
            }
        }
        let mut seen = BTreeSet::new();
        let mut stack = vec![from];
        while let Some(n) = stack.pop() {
            if n == to {
                return true;
            }
            if seen.insert(n)
                && let Some(next) = succ.get(&n)
            {
                stack.extend(next.iter().copied());
            }
        }
        false
    }
}
