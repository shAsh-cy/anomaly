//! Process, session and real-time order edges.
//!
//! An order edge goes from a transaction that completed with `ok` to one
//! invoked strictly after that completion, never between overlapping
//! transactions (SPEC section 3): an `info` transaction may still be
//! running after its completion was recorded, and a session may span
//! processes. Each kind forms a reduced graph in the style of Elle: an
//! edge `A -> B` is added only when `A` is on the group's frontier of
//! completed transactions at `B`'s invocation; every pruned pair is
//! implied by a path through the transaction that pruned it.

use crate::ctx::Ctx;
use crate::edges::{Label, Why};
use crate::store::NONE;
use crate::txn::Txn;
use anomaly_history::{EdgeSource, RuleId};
use rustc_hash::FxHashMap;

/// Add process, session and real-time edges.
pub(crate) fn run(c: &mut Ctx<'_>) {
    reduced(c, |t| Some(t.process), Label::Process, RuleId::Process);
    reduced(c, |t| Some(t.session), Label::Session, RuleId::Session);
    reduced(c, |_| Some(0), Label::Realtime, RuleId::Realtime);
}

fn add(c: &mut Ctx<'_>, from: u32, to: u32, label: Label, rule: RuleId) {
    let fo = c.txns[from as usize].cite(c.ops);
    let to_op = c.txns[to as usize].invoke_pos;
    let to_op = c.ops.get(to_op).map_or(0, |o| o.index);
    let why = Why::new(rule, NONE, [fo, to_op]);
    c.e.add(from, to, label, EdgeSource::Order, why);
}

/// Edges `A -> B` within each group (process, session or everything) where
/// `A` completed with `ok` strictly before `B` was invoked, as a reduced
/// graph: an edge is added only from the group's frontier of completed
/// transactions; every pruned pair is implied by a path.
fn reduced(c: &mut Ctx<'_>, key: impl Fn(&Txn) -> Option<u32>, label: Label, rule: RuleId) {
    // (group, time, 0 = invoke or 1 = complete, txn)
    let mut ev: Vec<(u32, u64, u8, u32)> = Vec::new();
    for (i, t) in c.txns.iter().enumerate() {
        let Some(k) = key(t).filter(|_| t.included) else {
            continue;
        };
        let i = u32::try_from(i).unwrap_or(NONE);
        ev.push((k, t.invoke_time(c.ops), 0, i));
        if t.committed()
            && let Some(ct) = t.complete_time(c.ops)
        {
            ev.push((k, ct, 1, i));
        }
    }
    ev.sort_unstable();
    let mut group = None;
    let mut frontier: Vec<u32> = Vec::new();
    let mut preds: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    let mut pruned = vec![false; c.txns.len()];
    for (k, _, kind, t) in ev {
        if group != Some(k) {
            group = Some(k);
            frontier.clear();
        }
        if kind == 0 {
            for &a in &frontier {
                add(c, a, t, label, rule);
            }
            if !frontier.is_empty() {
                preds.insert(t, frontier.clone());
            }
            continue;
        }
        if let Some(ps) = preds.remove(&t) {
            for p in ps {
                if let Some(x) = pruned.get_mut(p as usize) {
                    *x = true;
                }
            }
            frontier.retain(|&a| !pruned.get(a as usize).copied().unwrap_or(false));
        }
        frontier.push(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edges::Edges;
    use crate::findings::Findings;
    use crate::store::Store;
    use crate::txn::pair;
    use anomaly_history::{Op, OpType};

    fn op(index: u64, process: u32, session: u32, kind: OpType, time: u64) -> Op {
        Op {
            index,
            process,
            session,
            kind,
            time,
            txn: vec![],
            endpoint: None,
            error: None,
        }
    }

    #[test]
    fn reduced_realtime_and_chains() {
        // T0 [0,1], T1 [2,3], T2 [4,5] serial on different processes; T3
        // overlaps T2; T4 is an info transaction on T0's session.
        let ops = vec![
            op(0, 0, 0, OpType::Invoke, 0),
            op(1, 0, 0, OpType::Ok, 1),
            op(2, 1, 1, OpType::Invoke, 2),
            op(3, 1, 1, OpType::Ok, 3),
            op(4, 2, 2, OpType::Invoke, 4),
            op(5, 3, 3, OpType::Invoke, 4),
            op(6, 2, 2, OpType::Ok, 5),
            op(7, 3, 3, OpType::Ok, 6),
            op(8, 4, 0, OpType::Invoke, 7),
            op(9, 4, 0, OpType::Info, 8),
            op(10, 0, 0, OpType::Invoke, 9),
            op(11, 0, 0, OpType::Ok, 10),
        ];
        let mut txns = pair(&ops);
        txns[4].included = true;
        let mut c = Ctx {
            ops: &ops,
            txns,
            s: Store::default(),
            e: Edges::default(),
            f: Findings::default(),
        };
        run(&mut c);
        c.e.finish();
        let got: Vec<(u32, u32, Label)> =
            c.e.list.iter().map(|e| (e.from, e.to, e.label)).collect();
        let rt: Vec<(u32, u32)> = got
            .iter()
            .filter(|e| e.2 == Label::Realtime)
            .map(|e| (e.0, e.1))
            .collect();
        // 0->1, 1->2, 1->3, then 2 and 3 -> 4 and 5; 0->2 is pruned.
        assert_eq!(
            rt,
            vec![(0, 1), (1, 2), (1, 3), (2, 4), (2, 5), (3, 4), (3, 5)]
        );
        assert!(got.contains(&(0, 5, Label::Process)));
        assert!(got.contains(&(0, 4, Label::Session)));
        assert!(!got.iter().any(|e| e.0 == 4));
    }
}
