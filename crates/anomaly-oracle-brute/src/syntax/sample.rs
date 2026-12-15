//! One small history of the syntactic space chosen by a byte string, for
//! the `oracle_diff` fuzz target and its seeded property test.
//!
//! Each byte picks one choice (`byte % n`); when the bytes run out every
//! further choice is 0, so every byte string decodes to a history and a
//! short string to a short one. The space is wider than the exhaustive
//! sets: up to 4 transactions of up to 3 micro-operations on up to 3 rows
//! in two groups (weights reused across groups), `attr` 0 to 2, any predicate bounds, every outcome, any
//! real-time order with shared processes and sessions, and results that
//! are mostly ones some completion explains (the reduced domains) and
//! sometimes any token sequence, `attr`, count or sum. One choice in 16
//! gives two rows of a group the same weight.

use super::domain::{Ctx, W, lay_out, number, version_attr};
use super::layout::Layout;
use crate::enumerate::{Letter, OpKind};
use anomaly_history::io::History;
use anomaly_history::{AggFn, Mop, OpType, Pred, PredRow, Trace};

/// Most transactions.
pub const MAX_TXNS: usize = 4;
/// Most micro-operations per transaction.
pub const MAX_MOPS: usize = 3;
/// Rows `1..=MAX_ROWS`; row `r` is in group `r % 2` with `wbit`
/// `(r - 1) / 2`.
pub const MAX_ROWS: u64 = 3;
/// `attr` values are `0..=MAX_ATTR`.
pub const MAX_ATTR: i64 = 2;

/// Byte-driven choices.
pub(crate) struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bytes<'_> {
    /// A choice in `0..n` (0 when `n` is 0 or the bytes ran out).
    pub(crate) fn below(&mut self, n: usize) -> usize {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        if n == 0 { 0 } else { usize::from(b) % n }
    }

    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
}

const KINDS: [OpKind; 9] = [
    OpKind::R,
    OpKind::Ap,
    OpKind::Mv,
    OpKind::Ins,
    OpKind::Del,
    OpKind::Ups,
    OpKind::Pr,
    OpKind::Count,
    OpKind::Sum,
];

const OUTCOMES: [OpType; 4] = [OpType::Ok, OpType::Fail, OpType::Info, OpType::Invoke];

fn attr(c: &mut Bytes<'_>) -> i64 {
    i64::try_from(c.below(usize::try_from(MAX_ATTR).unwrap_or(0) + 1)).unwrap_or(0)
}

fn pred(c: &mut Bytes<'_>) -> Pred {
    let (a, b) = (attr(c), attr(c));
    let grp = c.chance(3).then(|| i16::try_from(c.below(2)).unwrap_or(0));
    match c.below(4) {
        0 => Pred {
            lo: Some(a),
            hi: None,
            grp,
        },
        1 => Pred {
            lo: None,
            hi: Some(a),
            grp,
        },
        2 => Pred {
            lo: Some(a.min(b)),
            hi: Some(a.max(b)),
            grp,
        },
        _ => Pred {
            lo: None,
            hi: None,
            grp,
        },
    }
}

/// A random layout: an event order, then processes and sessions shared
/// only between transactions that run one after another, and never after
/// one whose outcome is unknown.
fn layout(c: &mut Bytes<'_>, outcomes: &[OpType]) -> Layout {
    let n = outcomes.len();
    let mut events = Vec::new();
    let mut next: Vec<u8> = vec![0; n];
    loop {
        let open: Vec<usize> = (0..n)
            .filter(|&i| next[i] == 0 || (next[i] == 1 && outcomes[i] != OpType::Invoke))
            .collect();
        if open.is_empty() {
            break;
        }
        let i = open[c.below(open.len())];
        events.push((i, next[i] == 1));
        next[i] += 1;
    }
    let pos = |e: (usize, bool)| events.iter().position(|&x| x == e);
    let assign = |c: &mut Bytes<'_>| {
        let mut label = vec![0u32; n];
        let mut last: Vec<(u32, usize)> = Vec::new(); // (label, last txn)
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| pos((i, false)));
        for i in order {
            let free: Vec<usize> = last
                .iter()
                .enumerate()
                .filter(|(_, (_, t))| {
                    !matches!(outcomes[*t], OpType::Info | OpType::Invoke)
                        && pos((*t, true)) < pos((i, false))
                })
                .map(|(k, _)| k)
                .collect();
            if !free.is_empty() && c.chance(2) {
                let k = free[c.below(free.len())];
                label[i] = last[k].0;
                last[k].1 = i;
            } else {
                let l = u32::try_from(last.len() + 1).unwrap_or(0);
                label[i] = l;
                last.push((l, i));
            }
        }
        label
    };
    let process = assign(c);
    let session = assign(c);
    Layout {
        events,
        process,
        session,
        key: Vec::new(),
    }
}

/// The history the bytes choose.
pub fn from_bytes(data: &[u8]) -> History {
    let mut c = Bytes { data, at: 0 };
    let n = 1 + c.below(MAX_TXNS);
    let rows = 1 + c.below(usize::try_from(MAX_ROWS).unwrap_or(1));
    let rows = u64::try_from(rows).unwrap_or(1);
    let same_weight = c.chance(16);
    let preds: Vec<Pred> = (0..2).map(|_| pred(&mut c)).collect();
    let mut txns = Vec::new();
    for _ in 0..n {
        let outcome = OUTCOMES[c.below(OUTCOMES.len())];
        let len = 1 + c.below(MAX_MOPS);
        let letters: Vec<Letter> = (0..len)
            .map(|_| {
                let kind = KINDS[c.below(KINDS.len())];
                Letter {
                    kind,
                    row: 1 + u64::try_from(c.below(usize::try_from(rows).unwrap_or(1)))
                        .unwrap_or(0),
                    attr: attr(&mut c),
                    pred: c.below(preds.len()),
                }
            })
            .collect();
        txns.push((outcome, letters));
    }
    let outcomes: Vec<OpType> = txns.iter().map(|t| t.0).collect();
    let lay = layout(&mut c, &outcomes);
    history_of(&mut c, &txns, &lay, rows, &preds, same_weight)
}

/// Longest trace a sampled result holds.
const MAX_TRACE: usize = 4;

fn history_of(
    c: &mut Bytes<'_>,
    txns: &[(OpType, Vec<Letter>)],
    lay: &Layout,
    rows: u64,
    preds: &[Pred],
    same_weight: bool,
) -> History {
    let (writes, toks) = number(txns);
    let ids = 0..=rows;
    let attrs: Vec<i64> = (0..=MAX_ATTR).collect();
    let cx = Ctx {
        rows,
        attrs: &attrs,
        preds,
        max_trace: MAX_TRACE,
        full: false,
        grp: ids.clone().map(|r| i16::from(r % 2 == 1)).collect(),
        // Weights count up from 2^0 within each group, as the workload
        // generator assigns them: rows 1 and 2 (groups 1 and 0) both have
        // `wbit` 0, row 3 (group 1, with row 1) has `wbit` 1, or 0 with
        // `same_weight`.
        wbit: ids
            .map(|r| {
                if same_weight && r == 3 {
                    0
                } else {
                    u32::try_from(r.saturating_sub(1) / 2).unwrap_or(0)
                }
            })
            .collect(),
        writes,
    };
    let full = Ctx {
        full: true,
        writes: cx.writes.clone(),
        grp: cx.grp.clone(),
        wbit: cx.wbit.clone(),
        ..cx
    };
    let mut out = Vec::with_capacity(txns.len());
    for ((outcome, letters), t) in txns.iter().zip(&toks) {
        let mut mops = Vec::with_capacity(letters.len());
        for (l, &tok) in letters.iter().zip(t) {
            let base = preds.get(l.pred).copied().unwrap_or(Pred {
                lo: None,
                hi: None,
                grp: None,
            });
            let mut m = mop(&cx, *l, tok, base);
            if *outcome == OpType::Ok {
                let k = if c.chance(8) { &full } else { &cx };
                result(c, k, &mut m, tok);
            }
            mops.push(m);
        }
        out.push(mops);
    }
    let outcomes: Vec<OpType> = txns.iter().map(|t| t.0).collect();
    lay_out(&outcomes, lay, &out)
}

/// A trace of `row`: each next token chosen among those that may follow
/// (any unused token of the row with `full`), up to `MAX_TRACE` long.
fn trace(c: &mut Bytes<'_>, k: &Ctx<'_>, row: u64, min: usize, ending: Option<u64>) -> Trace {
    let pool: Vec<W> = k.writes.iter().copied().filter(|w| w.row == row).collect();
    let len = min + c.below(MAX_TRACE + 1 - min);
    let mut cur: Vec<W> = Vec::new();
    while cur.len() < len {
        let next: Vec<W> = pool
            .iter()
            .copied()
            .filter(|w| !cur.iter().any(|x| x.tok == w.tok) && k.may_follow(&cur, w))
            .filter(|w| Some(w.tok) != ending)
            .collect();
        if next.is_empty() {
            break;
        }
        cur.push(next[c.below(next.len())]);
    }
    if let Some(e) = ending.and_then(|e| pool.iter().find(|w| w.tok == e)) {
        // An upsert's own token ends its trace; with the reduced domains
        // the prefix must allow it, else the upsert created the row.
        if !k.may_follow(&cur, e) {
            cur.clear();
        }
        cur.push(*e);
    }
    cur.iter().map(|w| w.tok).collect()
}

fn result(c: &mut Bytes<'_>, k: &Ctx<'_>, m: &mut Mop, tok: u64) {
    match m {
        Mop::R { id, out, .. } => *out = Some(trace(c, k, *id, 0, None)),
        Mop::Ups { id, out, .. } => *out = Some(trace(c, k, *id, 0, Some(tok))),
        Mop::Pr { pred, out, .. } => {
            let mut rows = Vec::new();
            for row in 1..=k.rows {
                if c.chance(2) {
                    continue;
                }
                let t = trace(c, k, row, 1, None);
                let ws: Vec<W> = t
                    .iter()
                    .filter_map(|tok| k.writes.iter().find(|w| w.tok == *tok).copied())
                    .collect();
                let attr = if k.full { attr(c) } else { version_attr(&ws) };
                if t.is_empty() || (!k.full && !pred.sat(attr, k.grp_of(row))) {
                    continue;
                }
                rows.push(PredRow {
                    id: row,
                    trace: t,
                    attr,
                });
            }
            *out = Some(rows);
        }
        Mop::Agg {
            pred, func, out, ..
        } => {
            let rows = if k.full {
                (1..=k.rows).collect()
            } else {
                k.could_match(pred)
            };
            let v: u64 = if *func == AggFn::Count {
                let extra = u64::from(k.full);
                u64::try_from(c.below(rows.len() + 1)).unwrap_or(0)
                    + extra * u64::try_from(c.below(2)).unwrap_or(0)
            } else {
                let mut v = 0u64;
                for r in rows {
                    if c.chance(2) {
                        v |= 1 << k.wbit_of(r).min(63);
                    }
                }
                if k.full && c.chance(4) {
                    v |= 1 << c.below(8);
                }
                v
            };
            *out = Some(v.to_string());
        }
        Mop::Ap { .. } | Mop::Mv { .. } | Mop::Ins { .. } | Mop::Del { .. } => {}
    }
}

/// The micro-operation for letter `l`, without a result. Aggregates
/// without a group get group 0 (format 2).
fn mop(k: &Ctx<'_>, l: Letter, tok: u64, pred: Pred) -> Mop {
    let (tbl, id, attr) = (0u16, l.row, l.attr);
    let (wbit, grp) = (k.wbit_of(id), k.grp_of(id));
    match l.kind {
        OpKind::Ap => Mop::Ap { tbl, id, tok },
        OpKind::Mv => Mop::Mv { tbl, id, tok, attr },
        OpKind::Del => Mop::Del { tbl, id, tok },
        OpKind::Ins => Mop::Ins {
            tbl,
            id,
            tok,
            attr,
            wbit,
            grp,
        },
        OpKind::Ups => Mop::Ups {
            tbl,
            id,
            tok,
            attr,
            wbit,
            grp,
            out: None,
        },
        OpKind::R => Mop::R {
            tbl,
            id,
            lock: false,
            out: None,
        },
        OpKind::Pr => Mop::Pr {
            tbl,
            pred,
            lock: false,
            out: None,
        },
        OpKind::Count | OpKind::Sum => Mop::Agg {
            tbl,
            pred: Pred {
                grp: pred.grp.or(Some(0)),
                ..pred
            },
            func: if l.kind == OpKind::Count {
                AggFn::Count
            } else {
                AggFn::Sum
            },
            out: None,
        },
    }
}
