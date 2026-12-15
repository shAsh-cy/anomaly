//! Predicate reads: H1 checks on returned rows and H3/H4 bound edges for
//! rows a read did not return.
//!
//! Soundness notes (see the module docs of `versions` for why the chain is
//! exact):
//! - The candidate set includes every version whose satisfaction is
//!   unknown, and every unobserved version after the chain, so `lo` is never
//!   later and `hi` never earlier than the version actually read.
//! - `absent` never satisfies a predicate, so for a row the read did not
//!   return `lo` is always `absent` and H4-lo derives no edge there. H4-lo
//!   fires only for aggregate members (H6).
//! - When an unobserved version may be a candidate, `hi` is unknown and no
//!   H4-hi edge is derived.
//! - Rows the reading transaction writes are skipped: its own versions are
//!   not part of what the snapshot can show and would turn a `ww` path into
//!   a claimed anti-dependency.

use crate::ctx::Ctx;
use crate::edges::Label;
use crate::item::writes_row;
use crate::pindex::{Index, sat, tail};
use crate::store::{NONE, WKind};
use crate::text::pred_text;
use anomaly_history::{EdgeSource, Mop, NonCycle, Pred, PredRow, RuleId};

/// Check returned rows (H1) and record `attr` values that predicate reads
/// revealed for versions whose `attr` was unknown.
pub(crate) fn observe(c: &mut Ctx<'_>) {
    for t in 0..c.txns.len() {
        if !c.txns[t].committed() {
            continue;
        }
        let ops = c.ops;
        let tu = u32::try_from(t).unwrap_or(NONE);
        for m in c.txns[t].mops(ops) {
            if let Mop::Pr {
                tbl,
                pred,
                out: Some(rows),
                ..
            } = m
            {
                for pr in rows {
                    check_returned(c, tu, *tbl, pred, pr);
                }
            }
        }
    }
}

fn check_returned(c: &mut Ctx<'_>, txn: u32, tbl: u16, pred: &Pred, pr: &PredRow) {
    let Some(row) = c.s.row_of(tbl, pr.id) else {
        return;
    };
    // The group of the version read is that of the write that created it
    // (its first token), which may be a dirty insert of a transaction that
    // failed rather than the row's committed creator.
    let grp = pr
        .trace
        .first()
        .and_then(|&t| c.s.writer(row, t))
        .filter(|w| matches!(w.kind, WKind::Ins | WKind::Ups))
        .map(|w| w.grp);
    let info = &mut c.s.rows[row as usize];
    let range = Pred { grp: None, ..*pred };
    let len = pr.trace.len();
    let problem = if len == 0 {
        Some("with an empty trace".to_string())
    } else if !range.sat(pr.attr, 0) || pred.grp.zip(grp).is_some_and(|(a, b)| a != b) {
        Some(format!("with attr {} that does not match", pr.attr))
    } else if info.broken || !info.chain.starts_with(&pr.trace) {
        // A version outside the chain is a dirty read (G1a).
        None
    } else {
        match info.attrs.get_mut(len) {
            Some(Some(a)) if *a != pr.attr => Some(format!(
                "with attr {} but version {len} has attr {a}",
                pr.attr
            )),
            Some(slot @ None) => {
                *slot = Some(pr.attr);
                None
            }
            _ => None,
        }
    };
    if let Some(why) = problem {
        let detail = format!(
            "T{txn} read rows with {} and returned row {} of table {tbl} {why}.",
            pred_text(pred),
            pr.id
        );
        c.f.add(NonCycle::PredicateMismatch, vec![txn], detail);
    }
}

/// H3/H4 edges for every committed predicate read.
pub(crate) fn bound_edges(c: &mut Ctx<'_>, idx: &mut Index) {
    for t in 0..c.txns.len() {
        if !c.txns[t].committed() {
            continue;
        }
        let ops = c.ops;
        let mops = c.txns[t].mops(ops);
        let tu = u32::try_from(t).unwrap_or(NONE);
        for m in mops {
            let Mop::Pr {
                tbl,
                pred,
                out: Some(rows),
                ..
            } = m
            else {
                continue;
            };
            for row in idx.h4_rows(*tbl, pred) {
                let id = c.s.rows[row as usize].id;
                if rows.iter().any(|r| r.id == id) || writes_row(mops, *tbl, id) {
                    continue;
                }
                unmatched(c, idx, tu, row, pred, RuleId::H4Hi);
            }
        }
    }
}

/// SPEC 4.1, H4 rw half: the last observed version satisfies `p`, no `ok`
/// or `info` transaction deletes the row, and every unobserved `ins`, `mv`
/// or `ups` of an `ok` or `info` transaction sets an `attr` satisfying `p`.
/// Then the version read is in the chain and before its last version.
fn rw_condition(c: &Ctx<'_>, row: u32, pred: &Pred) -> bool {
    let info = &c.s.rows[row as usize];
    let len = info.chain.len();
    if len == 0 || sat(info, len, pred) != Some(true) || info.dels > 0 {
        return false;
    }
    info.tail.iter().all(|&wi| {
        let Some(w) = c.s.writes.get(wi as usize) else {
            return false;
        };
        match w.kind {
            WKind::Ap => true,
            WKind::Del => false,
            WKind::Ins | WKind::Mv | WKind::Ups => {
                let grp = info.grp.unwrap_or(0);
                pred.sat(w.attr, grp) && (pred.grp.is_none() || info.grp.is_some())
            }
        }
    })
}

/// R did not see row `row` match `p`: it read a version that does not
/// satisfy `p`. Derive `R =>rw writer(succ(hi))`.
pub(crate) fn unmatched(
    c: &mut Ctx<'_>,
    idx: &mut Index,
    txn: u32,
    row: u32,
    pred: &Pred,
    rule: RuleId,
) {
    let info = &c.s.rows[row as usize];
    if info.broken || !rw_condition(c, row, pred) {
        return;
    }
    let Some(hi) = idx.last_unsat(info, row, pred) else {
        return;
    };
    let cand = Some((0, u32::try_from(hi).unwrap_or(NONE)));
    for s in c.successors(row, hi) {
        let extra = (Some(*pred), cand, s.tail);
        c.edge(
            txn,
            s.txn,
            Label::RwPred,
            EdgeSource::Predicate,
            rule,
            row,
            NONE,
            extra,
        );
    }
}

/// R saw row `row` match `p` (H6 membership): it read a version that
/// satisfies `p`. Derive `writer(lo) =>wr R` and `R =>rw writer(succ(hi))`.
pub(crate) fn matched(c: &mut Ctx<'_>, txn: u32, row: u32, pred: &Pred) {
    let info = &c.s.rows[row as usize];
    if info.broken {
        return;
    }
    let len = info.chain.len();
    let tl = tail(&c.s, info, pred);
    let maybe = |k: usize| sat(info, k, pred) != Some(false);
    let lo = (1..=len).find(|&k| maybe(k));
    let hi = if tl.maybe_sat {
        None
    } else {
        (1..=len).rev().find(|&k| maybe(k))
    };
    let lo32 = lo.map_or(NONE, |k| u32::try_from(k).unwrap_or(NONE));
    // When `hi` lies among unobserved versions the interval runs to the
    // end of the chain; only the `wr` edge is derived then.
    let hi32 = u32::try_from(hi.unwrap_or(len)).unwrap_or(NONE);
    let cand = Some((lo32, hi32));
    // SPEC 4.1 H6: only when the first matching version is its writer's
    // final write to the row.
    if let Some(lo) = lo
        && c.s.version_writer(row, lo).is_some_and(|w| w.is_final)
        && let Some(w) = c.writer_txn(row, lo)
    {
        let extra = (Some(*pred), cand, NONE);
        c.edge(
            w,
            txn,
            Label::Wr,
            EdgeSource::Predicate,
            RuleId::H6,
            row,
            NONE,
            extra,
        );
    }
    if let Some(hi) = hi {
        for s in c.successors(row, hi) {
            let extra = (Some(*pred), cand, s.tail);
            c.edge(
                txn,
                s.txn,
                Label::RwPred,
                EdgeSource::Predicate,
                RuleId::H6,
                row,
                NONE,
                extra,
            );
        }
    }
}
