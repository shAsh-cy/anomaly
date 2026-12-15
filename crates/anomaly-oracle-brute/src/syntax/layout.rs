//! Real-time, process and session layouts of a skeleton's transactions.
//!
//! A layout is an order of invocation and completion events plus a process
//! and a session per transaction. What the checker and the oracle can see
//! of it are the order edges: from a transaction that completed `ok` to
//! one invoked later, tagged real-time, and also session or process when
//! both share one. Layouts with the same edges are listed once (`key`).

use super::Orders;
use anomaly_history::OpType;
use std::collections::BTreeSet;

/// One layout of `n` transactions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    /// Events in history order: (transaction, completion?).
    pub events: Vec<(usize, bool)>,
    pub process: Vec<u32>,
    pub session: Vec<u32>,
    /// Order edges, `n * n`: bit 0 real-time, bit 1 session, bit 2 process.
    pub key: Vec<u8>,
}

/// Every layout of transactions with these outcomes, one per key.
pub(crate) fn layouts(outcomes: &[OpType], orders: Orders) -> Vec<Layout> {
    let n = outcomes.len();
    let done: Vec<bool> = outcomes.iter().map(|o| *o != OpType::Invoke).collect();
    let mut seqs = Vec::new();
    if orders == Orders::Concurrent {
        let mut e: Vec<(usize, bool)> = (0..n).map(|i| (i, false)).collect();
        e.extend((0..n).filter(|&i| done[i]).map(|i| (i, true)));
        seqs.push(e);
    } else {
        sequences(&done, &mut Vec::new(), &mut seqs);
    }
    let own: Vec<u32> = (0..n).map(|i| u32::try_from(i + 1).unwrap_or(0)).collect();
    let parts = if orders == Orders::Sessions {
        partitions(n)
    } else {
        vec![own.clone()]
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for ev in seqs {
        let before = precedes(&ev, n);
        for p in &parts {
            if !sequential(p, &before, outcomes) {
                continue;
            }
            for s in &parts {
                if !sequential(s, &before, outcomes) {
                    continue;
                }
                let key = edge_key(outcomes, &before, p, s);
                if seen.insert(key.clone()) {
                    out.push(Layout {
                        events: ev.clone(),
                        process: p.clone(),
                        session: s.clone(),
                        key,
                    });
                }
            }
        }
    }
    out
}

/// Every event order with each invocation before its completion.
fn sequences(done: &[bool], cur: &mut Vec<(usize, bool)>, out: &mut Vec<Vec<(usize, bool)>>) {
    let total = done.len() + done.iter().filter(|d| **d).count();
    if cur.len() == total {
        out.push(cur.clone());
        return;
    }
    for i in 0..done.len() {
        let invoked = cur.contains(&(i, false));
        let next = if !invoked {
            (i, false)
        } else if done[i] && !cur.contains(&(i, true)) {
            (i, true)
        } else {
            continue;
        };
        cur.push(next);
        sequences(done, cur, out);
        cur.pop();
    }
}

/// `before[i][j]`: i completed before j was invoked.
fn precedes(ev: &[(usize, bool)], n: usize) -> Vec<Vec<bool>> {
    let pos = |e: (usize, bool)| ev.iter().position(|&x| x == e);
    let mut b = vec![vec![false; n]; n];
    for (i, row) in b.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            if let (Some(c), Some(v)) = (pos((i, true)), pos((j, false))) {
                *cell = i != j && c < v;
            }
        }
    }
    b
}

/// Set partitions of `0..n` as block labels from 1, in first-use order.
fn partitions(n: usize) -> Vec<Vec<u32>> {
    let mut out = Vec::new();
    let mut cur = Vec::with_capacity(n);
    grow(n, &mut cur, &mut out);
    out
}

fn grow(n: usize, cur: &mut Vec<u32>, out: &mut Vec<Vec<u32>>) {
    if cur.len() == n {
        out.push(cur.clone());
        return;
    }
    let top = cur.iter().copied().max().unwrap_or(0);
    for b in 1..=top + 1 {
        cur.push(b);
        grow(n, cur, out);
        cur.pop();
    }
}

/// A process or session runs one transaction at a time, and nothing
/// after one that ended `info` or never ended (Jepsen replaces a process
/// whose outcome is unknown).
fn sequential(labels: &[u32], before: &[Vec<bool>], outcomes: &[OpType]) -> bool {
    let n = labels.len();
    for i in 0..n {
        for j in i + 1..n {
            if labels[i] != labels[j] {
                continue;
            }
            let first = if before[i][j] {
                i
            } else if before[j][i] {
                j
            } else {
                return false;
            };
            if matches!(outcomes[first], OpType::Info | OpType::Invoke) {
                return false;
            }
        }
    }
    true
}

fn edge_key(outcomes: &[OpType], before: &[Vec<bool>], p: &[u32], s: &[u32]) -> Vec<u8> {
    let n = outcomes.len();
    let mut key = vec![0u8; n * n];
    for i in 0..n {
        if outcomes[i] != OpType::Ok {
            continue;
        }
        for j in 0..n {
            if before[i][j] {
                key[i * n + j] = 1 | u8::from(s[i] == s[j]) << 1 | u8::from(p[i] == p[j]) << 2;
            }
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        let ok2 = [OpType::Ok, OpType::Ok];
        assert_eq!(layouts(&ok2, Orders::Concurrent).len(), 1);
        // None, 0 before 1, 1 before 0.
        assert_eq!(layouts(&ok2, Orders::RealTime).len(), 3);
        // Each ordered pair: real-time only, + session, + process, + both.
        assert_eq!(layouts(&ok2, Orders::Sessions).len(), 9);
        // A transaction that never completes precedes nothing.
        let open = [OpType::Invoke, OpType::Ok];
        assert_eq!(layouts(&open, Orders::RealTime).len(), 2);
        assert_eq!(partitions(3).len(), 5);
        let ok3 = [OpType::Ok; 3];
        // Interval orders on three labelled elements.
        assert_eq!(layouts(&ok3, Orders::RealTime).len(), 19);
    }
}
