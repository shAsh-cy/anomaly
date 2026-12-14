//! Asynchronous replicas. Each replica applies the primary's commit log;
//! a replica read sees exactly the commits applied before its view was
//! fixed. Correct replicas apply in commit order. Under B7 a replica may
//! apply any pending commit whose rows no earlier pending commit touches,
//! so two replicas can apply independent commits in different orders.

use crate::store::{RowKey, TxnId};

/// One committed writing transaction, in commit order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommitRec {
    pub txn: TxnId,
    pub rows: Vec<(u16, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Replica {
    /// Commit sequence numbers in apply order.
    order: Vec<u32>,
    /// Apply position per commit sequence number.
    pos: Vec<Option<u32>>,
}

/// The commit log and every replica.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Replicas {
    log: Vec<CommitRec>,
    reps: Vec<Replica>,
}

impl Replicas {
    pub fn new(n: u8) -> Self {
        Replicas {
            log: Vec::new(),
            reps: vec![Replica::default(); usize::from(n)],
        }
    }

    pub fn count(&self) -> u8 {
        u8::try_from(self.reps.len()).unwrap_or(u8::MAX)
    }

    /// Append a commit; returns its sequence number.
    pub fn push(&mut self, txn: TxnId, rows: &[RowKey]) -> u32 {
        let seq = u32::try_from(self.log.len()).unwrap_or(u32::MAX);
        let mut ids: Vec<(u16, u64)> = rows.iter().map(|k| (k.tbl, k.id)).collect();
        ids.sort_unstable();
        ids.dedup();
        self.log.push(CommitRec { txn, rows: ids });
        for r in &mut self.reps {
            r.pos.push(None);
        }
        seq
    }

    /// Commits replica `r` may apply next.
    pub fn eligible(&self, r: u8, reorder: bool) -> Vec<u32> {
        let Some(rep) = self.reps.get(usize::from(r)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut pending_rows: Vec<&(u16, u64)> = Vec::new();
        for (seq, rec) in self.log.iter().enumerate() {
            if rep.pos.get(seq).copied().flatten().is_some() {
                continue;
            }
            if pending_rows.is_empty()
                || (reorder && !rec.rows.iter().any(|x| pending_rows.contains(&x)))
            {
                out.push(u32::try_from(seq).unwrap_or(u32::MAX));
            }
            if !reorder {
                break;
            }
            pending_rows.extend(rec.rows.iter());
        }
        out
    }

    /// Apply commit `seq` on replica `r`.
    pub fn apply(&mut self, r: u8, seq: u32) {
        if let Some(rep) = self.reps.get_mut(usize::from(r)) {
            let n = u32::try_from(rep.order.len()).unwrap_or(u32::MAX);
            if let Some(slot) = rep.pos.get_mut(seq as usize)
                && slot.is_none()
            {
                *slot = Some(n);
                rep.order.push(seq);
            }
        }
    }

    /// Number of commits replica `r` has applied.
    pub fn applied(&self, r: u8) -> u32 {
        self.reps
            .get(usize::from(r))
            .map_or(0, |rep| u32::try_from(rep.order.len()).unwrap_or(u32::MAX))
    }

    /// Whether commit `seq` was among the first `upto` applied on `r`.
    pub fn has(&self, r: u8, seq: u32, upto: u32) -> bool {
        self.reps
            .get(usize::from(r))
            .and_then(|rep| rep.pos.get(seq as usize).copied().flatten())
            .is_some_and(|p| p < upto)
    }

    /// Apply orders of every replica, as transaction ids.
    pub fn orders(&self) -> Vec<Vec<TxnId>> {
        self.reps
            .iter()
            .map(|rep| {
                rep.order
                    .iter()
                    .filter_map(|s| self.log.get(*s as usize).map(|c| c.txn))
                    .collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: u64) -> RowKey {
        RowKey { tbl: 0, id, dup: 0 }
    }

    #[test]
    fn in_order_and_reordered() {
        let mut r = Replicas::new(2);
        assert_eq!(r.count(), 2);
        assert_eq!(r.push(10, &[key(1)]), 0);
        assert_eq!(r.push(11, &[key(2)]), 1);
        assert_eq!(r.push(12, &[key(1), key(1)]), 2);
        assert_eq!(r.eligible(0, false), [0]);
        assert_eq!(r.eligible(0, true), [0, 1]);
        r.apply(1, 1);
        r.apply(1, 1);
        assert_eq!(r.eligible(1, true), [0]);
        r.apply(1, 0);
        assert_eq!(r.eligible(1, true), [2]);
        assert!(r.has(1, 1, 1) && !r.has(1, 0, 1) && r.has(1, 0, 2));
        assert_eq!(r.applied(1), 2);
        assert_eq!(r.orders(), vec![vec![], vec![11, 10]]);
        assert_eq!(r.eligible(5, true), Vec::<u32>::new());
        assert_eq!(r.applied(5), 0);
    }
}
