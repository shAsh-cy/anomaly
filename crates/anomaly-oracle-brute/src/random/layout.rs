//! Operation layout for random histories.

use super::RandomParams;
use anomaly_history::rng::SplitMix64;
use anomaly_history::{Mop, Op, OpType};
use std::collections::BTreeMap;

/// Lay transactions out as operations: transaction `i` is invoked at time
/// `10 i` and completes 5 to 25 later, so windows overlap. A process runs
/// one transaction at a time; a busy process is replaced by a fresh one.
pub(super) fn layout(
    rng: &mut SplitMix64,
    p: &RandomParams,
    txns: Vec<(OpType, Vec<Mop>)>,
) -> Vec<Op> {
    let mut events: Vec<(u64, u8, Op)> = Vec::new();
    let mut busy_until: BTreeMap<u32, u64> = BTreeMap::new();
    let mut fresh = p.processes.max(1);
    for (i, (kind, mops)) in (0u64..).zip(txns) {
        let start = 10 * i;
        let end = start + 5 + 10 * rng.below(3);
        let mut process = u32::try_from(rng.below(u64::from(p.processes.max(1)))).unwrap_or(0);
        if busy_until.get(&process).is_some_and(|&t| t >= start) {
            process = fresh;
            fresh += 1;
        }
        let session = u32::try_from(rng.below(u64::from(p.sessions.max(1)))).unwrap_or(0);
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
            op(
                OpType::Invoke,
                start,
                mops.iter().map(crate::build::strip_results).collect(),
            ),
        ));
        if kind == OpType::Invoke {
            // No completion: the process never runs again.
            busy_until.insert(process, u64::MAX);
            continue;
        }
        busy_until.insert(process, end);
        let mops = if kind == OpType::Ok {
            mops
        } else {
            mops.iter().map(crate::build::strip_results).collect()
        };
        events.push((end, 1, op(kind, end, mops)));
    }
    events.sort_by_key(|e| (e.0, e.1));
    events
        .into_iter()
        .zip(0u64..)
        .map(|((_, _, mut op), index)| {
            op.index = index;
            op
        })
        .collect()
}
