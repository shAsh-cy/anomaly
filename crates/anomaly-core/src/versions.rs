//! Version orders per row (SPEC section 3).
//!
//! Every write appends exactly one token, so an observed trace lists every
//! write that produced its version. The longest trace of a row therefore
//! fixes the order of all observed versions exactly; writes whose tokens are
//! never observed can only follow its last token (or never take effect).

use crate::findings::Findings;
use crate::store::{NONE, Store, TraceRef, WKind};
use crate::txn::{Status, Txn};
use anomaly_history::{NonCycle, Op, Token};
use rustc_hash::FxHashSet;

/// Build chains, check order and lifecycle, decide `info` inclusion (H8),
/// and compute tails, `attr`, `grp` and `wbit`.
pub(crate) fn infer(ops: &[Op], txns: &mut [Txn], s: &mut Store, f: &mut Findings) {
    longest_traces(ops, txns, s, f);
    assign_positions(s, f);
    include_observed_info(txns, s);
    for row in 0..s.rows.len() {
        let row = u32::try_from(row).unwrap_or(NONE);
        lifecycle(txns, s, row, f);
        tail_and_attrs(txns, s, row);
    }
}

/// Render a trace for messages, eliding long middles.
pub(crate) fn show_trace(t: &[Token]) -> String {
    let parts: Vec<String> = if t.len() > 8 {
        let head = t[..3].iter().map(ToString::to_string);
        let tail = t[t.len() - 3..].iter().map(ToString::to_string);
        head.chain(std::iter::once("...".to_string()))
            .chain(tail)
            .collect()
    } else {
        t.iter().map(ToString::to_string).collect()
    };
    format!("[{}]", parts.join(", "))
}

/// `t` without trailing tokens of transactions that failed, or, with
/// `info`, that may have aborted. Under read uncommitted such tokens can
/// be dirty reads; a write is never stacked on an uncommitted token
/// (that would be a dirty write, `G0`), so only trailing tokens can be.
pub(crate) fn trim<'t>(
    s: &Store,
    txns: &[Txn],
    row: u32,
    t: &'t [Token],
    info: bool,
) -> &'t [Token] {
    let mut n = t.len();
    while let Some(&tok) = n.checked_sub(1).and_then(|i| t.get(i)) {
        let st = s
            .writer(row, tok)
            .and_then(|w| txns.get(w.txn as usize))
            .map(|x| x.status);
        if st == Some(Status::Fail) || (info && st == Some(Status::Info)) {
            n -= 1;
        } else {
            break;
        }
    }
    &t[..n]
}

fn longest_traces(ops: &[Op], txns: &[Txn], s: &mut Store, f: &mut Findings) {
    let mut best: Vec<Option<(TraceRef, u32)>> = vec![None; s.rows.len()];
    for &(row, tr, txn) in &s.reads {
        let len = trim(s, txns, row, tr.get(ops), false).len();
        if let Some(slot) = best.get_mut(row as usize) {
            match slot {
                Some((b, _)) if trim(s, txns, row, b.get(ops), false).len() >= len => {}
                _ => *slot = Some((tr, txn)),
            }
        }
    }
    let mut reported: FxHashSet<u32> = FxHashSet::default();
    for &(row, tr, txn) in &s.reads {
        let Some(Some((b, btxn))) = best.get(row as usize) else {
            continue;
        };
        let long = trim(s, txns, row, b.get(ops), false);
        let short = trim(s, txns, row, tr.get(ops), false);
        if long.starts_with(short) || !reported.insert(row) {
            continue;
        }
        let (l2, s2) = (
            trim(s, txns, row, long, true),
            trim(s, txns, row, short, true),
        );
        let dirty = l2.starts_with(s2) || s2.starts_with(l2);
        if let Some(r) = s.rows.get(row as usize) {
            let (which, why) = if dirty {
                (
                    NonCycle::G1a,
                    " (one of them may be a read of a write that aborted)",
                )
            } else {
                (NonCycle::IncompatibleOrder, "")
            };
            let detail = format!(
                "Row {} of table {}: trace {} read by T{txn} is not a prefix of trace {} read by T{btxn}{why}.",
                r.id,
                r.tbl,
                show_trace(short),
                show_trace(long)
            );
            f.add(which, sorted(txn, *btxn), detail);
        }
        if let Some(r) = s.rows.get_mut(row as usize) {
            r.broken = true;
        }
    }
    for (row, slot) in best.into_iter().enumerate() {
        let row32 = u32::try_from(row).unwrap_or(NONE);
        if let Some((b, _)) = slot {
            let chain = trim(s, txns, row32, b.get(ops), false).to_vec();
            if let Some(r) = s.rows.get_mut(row) {
                r.chain = chain;
            }
        }
    }
}

fn sorted(a: u32, b: u32) -> Vec<u32> {
    if a == b {
        vec![a]
    } else {
        vec![a.min(b), a.max(b)]
    }
}

fn assign_positions(s: &mut Store, f: &mut Findings) {
    let mut seen: FxHashSet<Token> = FxHashSet::default();
    for row in 0..s.rows.len() {
        seen.clear();
        let chain = std::mem::take(&mut s.rows[row].chain);
        let mut dup = None;
        for (i, &tok) in chain.iter().enumerate() {
            if !seen.insert(tok) {
                dup = Some(tok);
                continue;
            }
            if let Some(&w) = s.tok.get(&tok)
                && let Some(w) = s.writes.get_mut(w as usize)
                && w.row as usize == row
            {
                w.pos = u32::try_from(i + 1).unwrap_or(NONE);
            }
        }
        let r = &mut s.rows[row];
        if let Some(tok) = dup {
            r.broken = true;
            let detail = format!(
                "Row {} of table {}: token {tok} appears twice in trace {}.",
                r.id,
                r.tbl,
                show_trace(&chain)
            );
            f.add(NonCycle::DuplicateElement, Vec::new(), detail);
        }
        r.chain = chain;
    }
}

/// H8: an `info` transaction is included if a committed read observed one
/// of its tokens.
fn include_observed_info(txns: &mut [Txn], s: &Store) {
    for w in &s.writes {
        if w.pos == NONE {
            continue;
        }
        if let Some(t) = txns.get_mut(w.txn as usize)
            && t.status == Status::Info
        {
            t.included = true;
        }
    }
}

fn lifecycle(txns: &[Txn], s: &mut Store, row: u32, f: &mut Findings) {
    let included = |t: u32| txns.get(t as usize).is_some_and(|t| t.included);
    let r = &s.rows[row as usize];
    let ins: Vec<u32> = r
        .writes
        .iter()
        .copied()
        .filter(|&w| s.writes[w as usize].kind == WKind::Ins && included(s.writes[w as usize].txn))
        .collect();
    let mut problem = None;
    let mut involved = Vec::new();
    let ok = |t: u32| txns.get(t as usize).is_some_and(Txn::committed);
    if ins.len() > 1 {
        involved = ins.iter().map(|&w| s.writes[w as usize].txn).collect();
        let sure = ins
            .iter()
            .filter(|&&w| ok(s.writes[w as usize].txn))
            .count();
        // An observed `info` insert may be a dirty read of an aborted one.
        problem = Some(if sure > 1 {
            (
                NonCycle::DuplicateElement,
                "two committed inserts".to_string(),
            )
        } else {
            (
                NonCycle::G1a,
                "an insert that may have aborted was read".to_string(),
            )
        });
    } else if let Some(&w) = ins.first() {
        let w = &s.writes[w as usize];
        if r.chain.first().is_some_and(|&t| t != w.tok) {
            involved.push(w.txn);
            let clean = trim(s, txns, row, &r.chain, true);
            // An insert of a transaction that did not commit with `ok` may
            // have failed on the existing row (and so aborted it): its
            // unobserved token says nothing about the row. The transaction
            // was included because a read saw another of its tokens, which
            // is then a read of an aborted write.
            let unapplied = !ok(w.txn) && !r.chain.contains(&w.tok);
            problem = Some(if unapplied {
                let msg = format!(
                    "insert token {} of a transaction that did not commit never applied, \
                     so a read of its other writes read an aborted write",
                    w.tok
                );
                (NonCycle::G1a, msg)
            } else if clean.first().is_none_or(|&t| t == w.tok) {
                let msg = format!(
                    "a read of a write that may have aborted precedes insert token {}",
                    w.tok
                );
                (NonCycle::G1a, msg)
            } else {
                let msg = format!("the trace does not start with insert token {}", w.tok);
                (NonCycle::LifecycleViolation, msg)
            });
        }
    }
    for (i, &tok) in r.chain.iter().enumerate() {
        if i + 1 < r.chain.len()
            && let Some(w) = s.writer(row, tok)
            && w.kind == WKind::Del
        {
            involved.push(w.txn);
            let msg = format!("token {} follows tombstone {tok}", r.chain[i + 1]);
            problem = Some((NonCycle::LifecycleViolation, msg));
        }
    }
    let r = &mut s.rows[row as usize];
    if let Some((which, msg)) = problem {
        r.broken = true;
        involved.sort_unstable();
        involved.dedup();
        let detail = format!(
            "Row {} of table {}: {msg} (trace {}).",
            r.id,
            r.tbl,
            show_trace(&r.chain)
        );
        f.add(which, involved, detail);
        return;
    }
    // An unobserved committed insert is still the first version.
    if r.chain.is_empty()
        && let Some(&w) = ins.first()
    {
        r.chain.push(s.writes[w as usize].tok);
        s.writes[w as usize].pos = 1;
    }
}

fn tail_and_attrs(txns: &[Txn], s: &mut Store, row: u32) {
    let failed = |t: u32| {
        txns.get(t as usize)
            .is_none_or(|t| t.status == Status::Fail)
    };
    let r = &s.rows[row as usize];
    let tail: Vec<u32> = r
        .writes
        .iter()
        .copied()
        .filter(|&w| {
            let w = &s.writes[w as usize];
            w.pos == NONE && !failed(w.txn)
        })
        .collect();
    let mut attrs = Vec::with_capacity(r.chain.len() + 1);
    attrs.push(None);
    let mut cur: Option<i64> = None;
    for (i, &tok) in r.chain.iter().enumerate() {
        cur = match s.writer(row, tok).map(|w| (w.kind, w.attr)) {
            Some((WKind::Ins | WKind::Mv, a)) => Some(a),
            Some((WKind::Ups, a)) if i == 0 => Some(a),
            Some((WKind::Ups | WKind::Ap, _)) => cur,
            Some((WKind::Del, _)) | None => None,
        };
        attrs.push(cur);
    }
    let creator = r
        .chain
        .first()
        .and_then(|&t| s.writer(row, t))
        .filter(|w| matches!(w.kind, WKind::Ins | WKind::Ups))
        .map(|w| (w.grp, w.wbit));
    let fallback = || {
        let mut it = r
            .writes
            .iter()
            .map(|&w| &s.writes[w as usize])
            .filter(|w| matches!(w.kind, WKind::Ins | WKind::Ups) && !failed(w.txn))
            .map(|w| (w.grp, w.wbit));
        let first = it.next()?;
        it.all(|x| x == first).then_some(first)
    };
    let gw = creator.or_else(fallback);
    let r = &mut s.rows[row as usize];
    r.tail = tail;
    r.attrs = attrs;
    r.grp = gw.map(|g| g.0);
    r.wbit = gw.map(|g| g.1);
}

#[cfg(test)]
mod tests {
    use super::show_trace;

    #[test]
    fn trace_display() {
        assert_eq!(show_trace(&[]), "[]");
        assert_eq!(show_trace(&[1, 2]), "[1, 2]");
        assert_eq!(
            show_trace(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
            "[1, 2, 3, ..., 8, 9, 10]"
        );
    }
}
