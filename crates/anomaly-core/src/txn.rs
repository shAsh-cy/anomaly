//! Transactions: each `invoke` paired with the next completion from the
//! same process. Indices are dense, in invoke order.

use anomaly_history::{Mop, Op, OpType, TxnRef};
use rustc_hash::FxHashMap;

/// Outcome of a transaction as recorded by the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    /// `ok`: committed.
    Ok,
    /// `fail`: definitely not committed.
    Fail,
    /// `info` or no completion: indeterminate.
    Info,
}

/// One transaction.
#[derive(Debug, Clone)]
pub(crate) struct Txn {
    pub(crate) process: u32,
    pub(crate) session: u32,
    pub(crate) status: Status,
    /// Committed, or an `info` transaction one of whose tokens was observed
    /// (H8). Only included transactions are graph nodes.
    pub(crate) included: bool,
    /// Position of the invoke in `History::ops`.
    pub(crate) invoke_pos: usize,
    /// Position of the completion, if any.
    pub(crate) complete_pos: Option<usize>,
    /// Position of the operation whose micro-operations are used: the
    /// completion when it carries any, else the invoke.
    pub(crate) body_pos: usize,
}

impl Txn {
    pub(crate) fn mops<'h>(&self, ops: &'h [Op]) -> &'h [Mop] {
        ops.get(self.body_pos).map_or(&[], |o| o.txn.as_slice())
    }

    pub(crate) fn committed(&self) -> bool {
        self.status == Status::Ok
    }

    /// The operation index used to cite this transaction in proofs.
    pub(crate) fn cite(&self, ops: &[Op]) -> u64 {
        let p = self.complete_pos.unwrap_or(self.invoke_pos);
        ops.get(p).map_or(0, |o| o.index)
    }

    pub(crate) fn invoke_time(&self, ops: &[Op]) -> u64 {
        ops.get(self.invoke_pos).map_or(0, |o| o.time)
    }

    pub(crate) fn complete_time(&self, ops: &[Op]) -> Option<u64> {
        self.complete_pos.and_then(|p| ops.get(p)).map(|o| o.time)
    }

    pub(crate) fn txn_ref(&self, idx: u32, ops: &[Op]) -> TxnRef {
        TxnRef {
            txn: idx,
            process: self.process,
            session: self.session,
            invoke: ops.get(self.invoke_pos).map_or(0, |o| o.index),
            complete: self.complete_pos.and_then(|p| ops.get(p)).map(|o| o.index),
        }
    }
}

/// Pair invokes with completions. An invoke whose process already has an
/// outstanding invoke closes the older one as indeterminate; a completion
/// with no outstanding invoke is ignored.
pub(crate) fn pair(ops: &[Op]) -> Vec<Txn> {
    let mut txns: Vec<Txn> = Vec::new();
    let mut open: FxHashMap<u32, usize> = FxHashMap::default();
    for (pos, op) in ops.iter().enumerate() {
        if op.kind == OpType::Invoke {
            open.insert(op.process, txns.len());
            txns.push(Txn {
                process: op.process,
                session: op.session,
                status: Status::Info,
                included: false,
                invoke_pos: pos,
                complete_pos: None,
                body_pos: pos,
            });
            continue;
        }
        let Some(t) = open.remove(&op.process) else {
            continue;
        };
        let Some(txn) = txns.get_mut(t) else {
            continue;
        };
        txn.complete_pos = Some(pos);
        txn.status = match op.kind {
            OpType::Ok => Status::Ok,
            OpType::Fail => Status::Fail,
            OpType::Info | OpType::Invoke => Status::Info,
        };
        if !op.txn.is_empty() {
            txn.body_pos = pos;
        }
        txn.included = txn.status == Status::Ok;
    }
    txns
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(index: u64, process: u32, kind: OpType, txn: Vec<Mop>) -> Op {
        Op {
            index,
            process,
            session: process,
            kind,
            time: index,
            txn,
            endpoint: None,
            error: None,
        }
    }

    #[test]
    fn pairs_by_process() {
        let ap = Mop::Ap {
            tbl: 0,
            id: 1,
            tok: 1,
        };
        let ops = vec![
            op(0, 0, OpType::Invoke, vec![ap.clone()]),
            op(1, 1, OpType::Invoke, vec![]),
            op(2, 1, OpType::Fail, vec![]),
            op(3, 0, OpType::Ok, vec![ap]),
            op(4, 2, OpType::Ok, vec![]),
            op(5, 3, OpType::Invoke, vec![]),
            op(6, 3, OpType::Invoke, vec![]),
            op(7, 3, OpType::Info, vec![]),
        ];
        let t = pair(&ops);
        assert_eq!(t.len(), 4);
        assert_eq!(t[0].status, Status::Ok);
        assert_eq!(t[0].body_pos, 3);
        assert!(t[0].included);
        assert_eq!(t[1].status, Status::Fail);
        assert_eq!(t[1].body_pos, 1);
        assert_eq!(t[2].status, Status::Info);
        assert_eq!(t[2].complete_pos, None);
        assert_eq!(t[3].status, Status::Info);
        assert_eq!(t[3].complete_pos, Some(7));
        assert_eq!(t[0].cite(&ops), 3);
        assert_eq!(t[2].cite(&ops), 5);
        assert_eq!(t[0].complete_time(&ops), Some(3));
        assert_eq!(t[0].invoke_time(&ops), 0);
        assert_eq!(t[0].mops(&ops).len(), 1);
        let r = t[2].txn_ref(2, &ops);
        assert_eq!((r.invoke, r.complete), (5, None));
    }
}
