//! Item dependencies (`ww`, `wr`, `rw`), `G1a` and `G1b`.

use crate::ctx::Ctx;
use crate::edges::Label;
use crate::store::{NONE, mop_id};
use crate::versions::show_trace;
use anomaly_history::{EdgeSource, Mop, NonCycle, RuleId, Token};

/// How a read is tagged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadKind {
    /// `r`: item edges.
    Item,
    /// A row returned by `pr` (H1).
    Returned,
    /// The prior version revealed by `ups` (H7).
    Upsert,
}

/// Whether `mops[..i]` writes row (`tbl`, `id`).
pub(crate) fn wrote_before(mops: &[Mop], i: usize, tbl: u16, id: u64) -> bool {
    mops.iter()
        .take(i)
        .any(|m| m.written_token().is_some() && m.tbl() == tbl && mop_id(m) == id)
}

/// Whether a read of row (`tbl`, `id`) at `mops[i]` with trace `tr` sees
/// the database rather than the transaction's own writes: it wrote the row
/// before only with `ap` or `mv`, and `tr` contains none of those tokens.
/// After an own applied write a read returns exactly that version, so such
/// a trace proves every earlier own update found no row and changed
/// nothing; the read then gets external edges, as in the oracle. Own
/// `ins`, `ups` and `del` always leave a mark (a token or the tombstone,
/// which reads as `[]`), so they keep the read internal.
///
/// ADR 0017: a read whose trace holds every own earlier token of the row
/// (none of them a delete) and ends in another token also gets external
/// edges. Every own write then took effect, so the transaction must have
/// read its own latest version; a trace ending past it is explained by no
/// completion under any model, and the read's edges (`wr` from the last
/// token's writer, which closes a `G1c` cycle with that writer's read of
/// the own version) add findings only where the oracle finds none.
pub(crate) fn sees_database(mops: &[Mop], i: usize, tbl: u16, id: u64, tr: &[Token]) -> bool {
    let own: Vec<&Mop> = mops
        .iter()
        .take(i)
        .filter(|m| m.written_token().is_some() && m.tbl() == tbl && mop_id(m) == id)
        .collect();
    let unapplied = |m: &&Mop| {
        matches!(m, Mop::Ap { .. } | Mop::Mv { .. })
            && m.written_token().is_some_and(|t| !tr.contains(&t))
    };
    let shown = |m: &&Mop| {
        !matches!(m, Mop::Del { .. }) && m.written_token().is_some_and(|t| tr.contains(&t))
    };
    let past_own = tr
        .last()
        .is_some_and(|l| own.iter().all(|m| m.written_token() != Some(*l)));
    own.is_empty() || own.iter().all(unapplied) || (own.iter().all(shown) && past_own)
}

/// Whether any micro-operation of `mops` writes row (`tbl`, `id`).
pub(crate) fn writes_row(mops: &[Mop], tbl: u16, id: u64) -> bool {
    wrote_before(mops, mops.len(), tbl, id)
}

/// `ww` edges along every row's version chain.
pub(crate) fn ww_edges(c: &mut Ctx<'_>) {
    for row in 0..c.s.rows.len() {
        let row = u32::try_from(row).unwrap_or(NONE);
        let r = &c.s.rows[row as usize];
        if r.broken {
            continue;
        }
        let n = r.chain.len();
        for k in 1..=n {
            if !c.installed(row, k) {
                continue;
            }
            let Some(from) = c.writer_txn(row, k) else {
                continue;
            };
            for s in c.successors(row, k) {
                let obs = u32::try_from(k).unwrap_or(NONE);
                let extra = (None, None, s.tail);
                c.edge(
                    from,
                    s.txn,
                    Label::Ww,
                    EdgeSource::Item,
                    RuleId::ItemWw,
                    row,
                    obs,
                    extra,
                );
            }
        }
    }
}

/// Item reads, returned rows and upsert reads of committed transactions.
pub(crate) fn read_edges(c: &mut Ctx<'_>) {
    for t in 0..c.txns.len() {
        if !c.txns[t].committed() {
            continue;
        }
        let ops = c.ops;
        let mops = c.txns[t].mops(ops);
        let t = u32::try_from(t).unwrap_or(NONE);
        for (i, m) in mops.iter().enumerate() {
            match m {
                Mop::R {
                    tbl,
                    id,
                    out: Some(tr),
                    ..
                } => {
                    let ext = sees_database(mops, i, *tbl, *id, tr);
                    read(c, t, (*tbl, *id), tr, ext, ReadKind::Item);
                }
                Mop::Pr {
                    tbl,
                    out: Some(rows),
                    pred,
                    ..
                } => {
                    for r in rows {
                        let ext = sees_database(mops, i, *tbl, r.id, &r.trace);
                        let kind = ReadKind::Returned;
                        read_pred(c, t, (*tbl, r.id), &r.trace, ext, kind, *pred);
                    }
                }
                Mop::Ups {
                    tbl,
                    id,
                    out: Some(tr),
                    ..
                } => {
                    let ext = !wrote_before(mops, i, *tbl, *id);
                    let prior = tr.split_last().map_or(&tr[..0], |(_, p)| p);
                    read(c, t, (*tbl, *id), prior, ext, ReadKind::Upsert);
                }
                _ => {}
            }
        }
    }
}

fn read(c: &mut Ctx<'_>, t: u32, key: (u16, u64), tr: &[Token], ext: bool, kind: ReadKind) {
    read_pred(
        c,
        t,
        key,
        tr,
        ext,
        kind,
        anomaly_history::Pred {
            lo: None,
            hi: None,
            grp: None,
        },
    );
}

fn read_pred(
    c: &mut Ctx<'_>,
    t: u32,
    key: (u16, u64),
    tr: &[Token],
    ext: bool,
    kind: ReadKind,
    pred: anomaly_history::Pred,
) {
    let Some(row) = c.s.row_of(key.0, key.1) else {
        return;
    };
    aborted_read(c, t, row, tr, kind);
    let info = &c.s.rows[row as usize];
    let (broken, dels) = (info.broken, info.dels);
    let k = tr.len();
    // A trace that is not a prefix of the chain ends in a failed write (a
    // dirty read, reported as G1a): no edge is derived from it.
    if !ext || broken || (k == 0 && kind == ReadKind::Returned) || !info.chain.starts_with(tr) {
        return;
    }
    let obs = u32::try_from(k).unwrap_or(NONE);
    let (rule_wr, rule_rw, src) = match kind {
        ReadKind::Item => (RuleId::ItemWr, RuleId::ItemRw, EdgeSource::Item),
        ReadKind::Returned => (RuleId::H1, RuleId::H1, EdgeSource::Predicate),
        ReadKind::Upsert => (RuleId::H7, RuleId::H7, EdgeSource::Item),
    };
    let p = (kind == ReadKind::Returned).then_some(pred);
    if k > 0 {
        if let Some(w) = c.writer_txn(row, k) {
            c.edge(w, t, Label::Wr, src, rule_wr, row, obs, (p, None, NONE));
            intermediate(c, t, row, tr);
        }
    } else if dels > 0 {
        // `[]` may be the tombstone: no edge is certain.
        return;
    }
    if kind == ReadKind::Upsert {
        // The next version is the upsert's own write.
        return;
    }
    // ADR 0011: a point read that found no row is an empty predicate read
    // of its key, so its anti-dependency is predicate-tagged.
    // A returned row's anti-dependency is item-tagged (H1), so its source
    // is item too: the source always names the tag of an rw edge.
    let (label, src) = if k == 0 && kind == ReadKind::Item {
        (Label::RwPred, EdgeSource::Predicate)
    } else {
        (Label::RwItem, EdgeSource::Item)
    };
    for s in c.successors(row, k) {
        let extra = (p, None, s.tail);
        c.edge(t, s.txn, label, src, rule_rw, row, obs, extra);
    }
}

/// `G1a`: a committed read observed a token of a failed transaction.
fn aborted_read(c: &mut Ctx<'_>, t: u32, row: u32, tr: &[Token], kind: ReadKind) {
    let bad = tr.iter().find_map(|&tok| {
        let w = c.s.writer(row, tok)?;
        c.failed(w.txn).then_some((tok, w.txn))
    });
    let Some((tok, w)) = bad else {
        return;
    };
    let r = &c.s.rows[row as usize];
    let which = if kind == ReadKind::Returned {
        NonCycle::G1aPredicate
    } else {
        NonCycle::G1a
    };
    let detail = format!(
        "T{t} read row {} of table {} as {}, which contains token {tok} written by T{w}, which failed.",
        r.id,
        r.tbl,
        show_trace(tr)
    );
    c.f.add(which, vec![w.min(t), w.max(t)], detail);
}

/// `G1b`: the version read ends with a token that is not its writer's
/// final write to the row.
fn intermediate(c: &mut Ctx<'_>, t: u32, row: u32, tr: &[Token]) {
    let Some(&last) = tr.last() else {
        return;
    };
    let Some(w) = c.s.writer(row, last) else {
        return;
    };
    if w.is_final || w.txn == t {
        return;
    }
    let wt = w.txn;
    let r = &c.s.rows[row as usize];
    let detail = format!(
        "T{t} read row {} of table {} as {}, ending in token {last}, an intermediate write of T{wt}.",
        r.id,
        r.tbl,
        show_trace(tr)
    );
    c.f.add(NonCycle::G1b, vec![wt.min(t), wt.max(t)], detail);
}

/// ADR 0010: every update reads the version it replaces, the token before
/// its own in the chain (or `absent`). The first write of a transaction to
/// a row gets item `wr` and `rw` edges, `G1a` and `G1b` for that read.
pub(crate) fn implicit_reads(c: &mut Ctx<'_>) {
    for row in 0..c.s.rows.len() {
        let row = u32::try_from(row).unwrap_or(NONE);
        if c.s.rows[row as usize].broken {
            continue;
        }
        let mut seen: Vec<u32> = Vec::new();
        for wi in 0..c.s.rows[row as usize].writes.len() {
            let w = &c.s.writes[c.s.rows[row as usize].writes[wi] as usize];
            let (t, pos) = (w.txn, w.pos);
            if seen.contains(&t) {
                continue;
            }
            seen.push(t);
            if pos == NONE
                || !c
                    .txns
                    .get(t as usize)
                    .is_some_and(crate::txn::Txn::committed)
            {
                continue;
            }
            implicit_read(c, t, row, pos as usize - 1);
        }
    }
}

fn implicit_read(c: &mut Ctx<'_>, t: u32, row: u32, k: usize) {
    let obs = u32::try_from(k).unwrap_or(NONE);
    if k > 0 {
        let tok = c.s.rows[row as usize].chain[k - 1];
        aborted_read(c, t, row, &[tok], ReadKind::Item);
        if let Some(w) = c.writer_txn(row, k) {
            let extra = (None, None, NONE);
            c.edge(
                w,
                t,
                Label::Wr,
                EdgeSource::Item,
                RuleId::ItemWr,
                row,
                obs,
                extra,
            );
            intermediate(c, t, row, &[tok]);
        }
    }
    for s in c.successors(row, k) {
        let extra = (None, None, s.tail);
        c.edge(
            t,
            s.txn,
            Label::RwItem,
            EdgeSource::Item,
            RuleId::ItemRw,
            row,
            obs,
            extra,
        );
    }
}
