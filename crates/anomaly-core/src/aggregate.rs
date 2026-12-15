//! Aggregates (H6) and `internal-predicate`.
//!
//! `SUM(w)` with distinct powers of two names the exact set of matching
//! rows; `COUNT` does when it is 0 or equals the number of rows that can
//! match. Both assume the history records every row of the table (every
//! insert is in the history), as the brute-force oracle does.

use crate::bits::Bits;
use crate::ctx::Ctx;
use crate::item::writes_row;
use crate::pindex::{Index, relevant};
use crate::predicate::{matched, unmatched};
use crate::store::{NONE, WKind};
use crate::text::pred_text;
use crate::txn::Txn;
use anomaly_history::{AggFn, Mop, NonCycle, Pred, RuleId};
use rustc_hash::FxHashMap;
use std::rc::Rc;

/// H6 edges and `aggregate-mismatch` for every committed aggregate.
pub(crate) fn run(c: &mut Ctx<'_>, idx: &mut Index) {
    let wbits = wbit_map(c);
    let broken = broken_rows(c);
    let mut rel = Relevant::default();
    for t in 0..c.txns.len() {
        if !c.txns[t].committed() {
            continue;
        }
        let ops = c.ops;
        let mops = c.txns[t].mops(ops);
        let tu = u32::try_from(t).unwrap_or(NONE);
        for (i, m) in mops.iter().enumerate() {
            let Mop::Agg {
                tbl,
                pred,
                func,
                out: Some(v),
            } = m
            else {
                continue;
            };
            let own_before = mops
                .iter()
                .take(i)
                .any(|m| m.written_token().is_some() && m.tbl() == *tbl);
            if own_before {
                continue;
            }
            let a = Agg {
                t: tu,
                tbl: *tbl,
                pred: *pred,
                mops,
                broken: broken.get(tbl).map_or(&[][..], Vec::as_slice),
            };
            let rows = rel.get(c, idx, *tbl, pred);
            match func {
                AggFn::Sum => sum(c, idx, &wbits, &a, &rows, v),
                AggFn::Count => count(c, idx, &a, &rows.rows, v),
            }
        }
    }
}

/// Relevant rows (H2) per `(table, predicate)`, ascending, and whether
/// one of them has an unknown weight. Relevance does not depend on the
/// reader, and a long history repeats predicates, so each distinct
/// predicate is evaluated once instead of once per aggregate: rows a long
/// history has deleted stay relevant (an aggregate may have read them
/// before the delete), so per-aggregate evaluation grows with the history.
#[derive(Default)]
struct Relevant {
    cache: FxHashMap<(u16, Pred), Rc<Rel>>,
}

struct Rel {
    rows: Vec<u32>,
    unknown_weight: bool,
}

impl Relevant {
    fn get(&mut self, c: &Ctx<'_>, idx: &mut Index, tbl: u16, p: &Pred) -> Rc<Rel> {
        Rc::clone(self.cache.entry((tbl, *p)).or_insert_with(|| {
            let rows: Vec<u32> = idx
                .rows(tbl, p)
                .into_iter()
                .filter(|&r| relevant(&c.s, &c.s.rows[r as usize], p))
                .collect();
            let unknown_weight = rows.iter().any(|&r| c.s.rows[r as usize].wbit.is_none());
            Rc::new(Rel {
                rows,
                unknown_weight,
            })
        }))
    }
}

struct Agg<'a> {
    t: u32,
    tbl: u16,
    pred: Pred,
    mops: &'a [Mop],
    /// Rows of the table with a broken version order.
    broken: &'a [u32],
}

/// (table, wbit) to row; `NONE` when two rows share a weight.
fn wbit_map(c: &Ctx<'_>) -> FxHashMap<(u16, u32), u32> {
    let mut m = FxHashMap::default();
    for (ri, r) in c.s.rows.iter().enumerate() {
        if let Some(b) = r.wbit {
            let ri = u32::try_from(ri).unwrap_or(NONE);
            m.entry((r.tbl, b)).and_modify(|e| *e = NONE).or_insert(ri);
        }
    }
    m
}

/// Report an impossible aggregate. When writes of transactions that failed
/// or may have aborted (`info`) would explain it, it may be a dirty read
/// (`G1a-predicate`, allowed at read uncommitted) rather than a definite
/// bug (SPEC 4.1, H8).
fn mismatch(c: &mut Ctx<'_>, a: &Agg<'_>, v: &str, why: &str, dirty: bool) {
    let (which, tail) = if dirty {
        (
            NonCycle::G1aPredicate,
            "; writes of transactions that may have aborted explain it",
        )
    } else {
        (NonCycle::AggregateMismatch, "")
    };
    let detail = format!(
        "T{} computed an aggregate over rows of table {} with {} and got {v}, but {why}{tail}.",
        a.t,
        a.tbl,
        pred_text(&a.pred)
    );
    c.f.add(which, vec![a.t], detail);
}

/// Writes of table `tbl` by transactions that failed or may have aborted:
/// rows they could make match `p`, and the weights of rows they insert.
fn dirty_writes(c: &Ctx<'_>, tbl: u16, p: &Pred) -> (Vec<u32>, Vec<u32>) {
    let mut rows = Vec::new();
    let mut wbits = Vec::new();
    for w in &c.s.writes {
        let r = &c.s.rows[w.row as usize];
        if r.tbl != tbl || c.txns.get(w.txn as usize).is_none_or(Txn::committed) {
            continue;
        }
        let creates = matches!(w.kind, WKind::Ins | WKind::Ups);
        if creates {
            wbits.push(w.wbit);
        }
        // The row's group may be unknown (inserted only by a failed
        // transaction): then any group may explain the result.
        let grp = if creates { Some(w.grp) } else { r.grp };
        let sets = creates || w.kind == WKind::Mv;
        let in_grp = grp.or(p.grp).unwrap_or(0);
        if sets && p.sat(w.attr, in_grp) {
            rows.push(w.row);
        }
    }
    rows.sort_unstable();
    rows.dedup();
    (rows, wbits)
}

fn edges_for(c: &mut Ctx<'_>, idx: &mut Index, a: &Agg<'_>, row: u32, is_member: bool) {
    let id = c.s.rows[row as usize].id;
    if writes_row(a.mops, a.tbl, id) {
        return;
    }
    if is_member {
        matched(c, a.t, row, &a.pred);
    } else {
        unmatched(c, idx, a.t, row, &a.pred, RuleId::H6);
    }
}

/// Rows whose version order is broken (they already carry their own
/// finding), per table. Their versions are unknown, so an aggregate may
/// have counted any of them: they widen every bound and give no edges.
fn broken_rows(c: &Ctx<'_>) -> FxHashMap<u16, Vec<u32>> {
    let mut m: FxHashMap<u16, Vec<u32>> = FxHashMap::default();
    for (ri, r) in c.s.rows.iter().enumerate() {
        if r.broken {
            m.entry(r.tbl)
                .or_default()
                .push(u32::try_from(ri).unwrap_or(NONE));
        }
    }
    m
}

fn sum(
    c: &mut Ctx<'_>,
    idx: &mut Index,
    wbits: &FxHashMap<(u16, u32), u32>,
    a: &Agg<'_>,
    rel: &Rel,
    v: &str,
) {
    let Some(bits) = Bits::parse_decimal(v) else {
        return;
    };
    let broken = a.broken;
    let unknown_weight =
        rel.unknown_weight || broken.iter().any(|&r| c.s.rows[r as usize].wbit.is_none());
    let mut members = Vec::new();
    for b in bits.ones() {
        match wbits.get(&(a.tbl, b)) {
            Some(&NONE) => return,
            Some(&row) if broken.contains(&row) => {}
            Some(&row) => members.push(row),
            None if !unknown_weight => {
                let dirty = dirty_writes(c, a.tbl, &a.pred).1.contains(&b);
                return mismatch(c, a, v, &format!("no row has weight 2^{b}"), dirty);
            }
            None => {}
        }
    }
    for &row in &members {
        if !relevant(&c.s, &c.s.rows[row as usize], &a.pred) {
            let id = c.s.rows[row as usize].id;
            let dirty = dirty_writes(c, a.tbl, &a.pred).0.contains(&row);
            return mismatch(c, a, v, &format!("row {id} never matches"), dirty);
        }
    }
    for &row in &members {
        edges_for(c, idx, a, row, true);
    }
    // Unmatched rows give H4 edges only if they can take one at all.
    for row in idx.h4_rows(a.tbl, &a.pred) {
        let w = c.s.rows[row as usize].wbit;
        if w.is_some_and(|w| !bits.get(w)) && rel.rows.binary_search(&row).is_ok() {
            edges_for(c, idx, a, row, false);
        }
    }
}

fn count(c: &mut Ctx<'_>, idx: &mut Index, a: &Agg<'_>, rel: &[u32], v: &str) {
    let Ok(n) = v.trim().parse::<u64>() else {
        return;
    };
    let total = rel.len() as u64;
    let maybe = a.broken.len() as u64;
    if n > total + maybe {
        let why = format!("only {total} rows can match");
        let extra = dirty_writes(c, a.tbl, &a.pred)
            .0
            .iter()
            .filter(|r| !rel.contains(r))
            .count() as u64;
        return mismatch(c, a, v, &why, n <= total + maybe + extra);
    }
    // With broken rows in the table, only COUNT 0 says which rows matched.
    if n != 0 && (n != total || maybe > 0) {
        return;
    }
    if n == 0 {
        // Unmatched rows give H4 edges only if they can take one at all.
        for row in idx.h4_rows(a.tbl, &a.pred) {
            if rel.binary_search(&row).is_ok() {
                edges_for(c, idx, a, row, false);
            }
        }
    } else {
        for &row in rel {
            edges_for(c, idx, a, row, true);
        }
    }
}

/// What one predicate read or aggregate saw.
#[derive(Debug, Clone)]
struct Seen {
    tbl: u16,
    pred: Pred,
    count: Option<u64>,
    ids: Option<Vec<u64>>,
    bits: Option<Bits>,
}

impl Seen {
    fn agrees(&self, o: &Seen) -> bool {
        same(self.count.as_ref(), o.count.as_ref())
            && same(self.ids.as_ref(), o.ids.as_ref())
            && same(self.bits.as_ref(), o.bits.as_ref())
    }
}

/// Equal when both are known.
fn same<T: PartialEq>(a: Option<&T>, b: Option<&T>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

/// `internal-predicate`: two predicate reads or aggregates of the same
/// predicate in one transaction, with no own write to the table between
/// them, that disagree.
pub(crate) fn internal_predicate(c: &mut Ctx<'_>) {
    for t in 0..c.txns.len() {
        if !c.txns[t].committed() {
            continue;
        }
        let ops = c.ops;
        let mut seen: Vec<Seen> = Vec::new();
        let mut bad: Vec<Pred> = Vec::new();
        for m in c.txns[t].mops(ops) {
            if m.written_token().is_some() {
                seen.retain(|s| s.tbl != m.tbl());
                continue;
            }
            let Some(now) = summary(c, m) else {
                continue;
            };
            let clash = seen
                .iter()
                .any(|s| s.tbl == now.tbl && s.pred == now.pred && !s.agrees(&now));
            if clash && !bad.contains(&now.pred) {
                bad.push(now.pred);
            }
            seen.push(now);
        }
        let tu = u32::try_from(t).unwrap_or(NONE);
        for p in bad {
            let detail = format!(
                "T{tu} read rows with {} twice without writing in between and saw different results.",
                pred_text(&p)
            );
            c.f.add(NonCycle::InternalPredicate, vec![tu], detail);
        }
    }
}

fn summary(c: &Ctx<'_>, m: &Mop) -> Option<Seen> {
    match m {
        Mop::Pr {
            tbl,
            pred,
            out: Some(rows),
            ..
        } => {
            let mut ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
            ids.sort_unstable();
            let mut bits = Some(Bits::default());
            for r in rows {
                let w =
                    c.s.row_of(*tbl, r.id)
                        .and_then(|x| c.s.rows[x as usize].wbit);
                match (w, bits.as_mut()) {
                    (Some(w), Some(b)) if !b.get(w) => b.set(w),
                    _ => bits = None,
                }
            }
            Some(Seen {
                tbl: *tbl,
                pred: *pred,
                count: Some(rows.len() as u64),
                ids: Some(ids),
                bits,
            })
        }
        Mop::Agg {
            tbl,
            pred,
            func,
            out: Some(v),
        } => {
            let (count, bits) = match func {
                AggFn::Count => (Some(v.trim().parse::<u64>().ok()?), None),
                AggFn::Sum => {
                    let b = Bits::parse_decimal(v)?;
                    (Some(b.count()), Some(b))
                }
            };
            Some(Seen {
                tbl: *tbl,
                pred: *pred,
                count,
                ids: None,
                bits,
            })
        }
        _ => None,
    }
}
