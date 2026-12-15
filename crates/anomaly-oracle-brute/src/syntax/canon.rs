//! A signature of a history that is the same for two histories exactly
//! when one is the other up to renaming of rows, transactions, processes,
//! sessions and tokens, and the interleaving of events with the same
//! order edges. Used to show that a given history lies in the syntactic
//! set. Brute force over permutations: for small histories only.

use anomaly_history::io::History;
use anomaly_history::{Mop, OpType, Token};
use std::collections::BTreeMap;
use std::fmt::Write as _;

struct Txn {
    outcome: OpType,
    mops: Vec<Mop>,
    invoke: usize,
    done: Option<usize>,
    process: u32,
    session: u32,
}

fn txns(h: &History) -> Vec<Txn> {
    let mut open: BTreeMap<u32, usize> = BTreeMap::new();
    let mut out: Vec<Txn> = Vec::new();
    for (pos, op) in h.ops.iter().enumerate() {
        if op.kind == OpType::Invoke {
            open.insert(op.process, out.len());
            out.push(Txn {
                outcome: OpType::Invoke,
                mops: op.txn.clone(),
                invoke: pos,
                done: None,
                process: op.process,
                session: op.session,
            });
        } else if let Some(t) = open.remove(&op.process) {
            out[t].outcome = op.kind;
            out[t].mops.clone_from(&op.txn);
            out[t].done = Some(pos);
        }
    }
    out
}

fn perms<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let x = rest.remove(i);
        for mut p in perms(&rest) {
            p.insert(0, x.clone());
            out.push(p);
        }
    }
    out
}

/// The signature of `h`.
pub fn signature(h: &History) -> String {
    let ts = txns(h);
    let mut rows: Vec<(u16, u64)> = ts
        .iter()
        .flat_map(|t| &t.mops)
        .filter_map(row_of)
        .chain(ts.iter().flat_map(|t| &t.mops).flat_map(pred_rows))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let order: Vec<usize> = (0..ts.len()).collect();
    let mut best: Option<String> = None;
    for sigma in perms(&order) {
        for rho in perms(&rows) {
            let s = render(&ts, &sigma, &rho);
            if best.as_ref().is_none_or(|b| s < *b) {
                best = Some(s);
            }
        }
    }
    best.unwrap_or_default()
}

fn row_of(m: &Mop) -> Option<(u16, u64)> {
    match m {
        Mop::R { tbl, id, .. }
        | Mop::Ap { tbl, id, .. }
        | Mop::Mv { tbl, id, .. }
        | Mop::Ins { tbl, id, .. }
        | Mop::Del { tbl, id, .. }
        | Mop::Ups { tbl, id, .. } => Some((*tbl, *id)),
        Mop::Pr { .. } | Mop::Agg { .. } => None,
    }
}

fn pred_rows(m: &Mop) -> Vec<(u16, u64)> {
    match m {
        Mop::Pr {
            tbl, out: Some(rs), ..
        } => rs.iter().map(|r| (*tbl, r.id)).collect(),
        _ => Vec::new(),
    }
}

/// `sigma[k]` is the old index of new transaction `k`; a row is renamed
/// to its position in `rho`, plus one.
fn render(ts: &[Txn], sigma: &[usize], rho: &[(u16, u64)]) -> String {
    let row = |k: (u16, u64)| rho.iter().position(|&r| r == k).map_or(0, |p| p + 1);
    let mut toks: BTreeMap<Token, usize> = BTreeMap::new();
    for &t in sigma {
        for m in &ts[t].mops {
            if let Some(tok) = m.written_token() {
                let n = toks.len() + 1;
                toks.entry(tok).or_insert(n);
            }
        }
    }
    let tk = |t: &Token| {
        toks.get(t)
            .map_or_else(|| format!("?{t}"), ToString::to_string)
    };
    let trace = |t: &[Token]| t.iter().map(tk).collect::<Vec<_>>().join(",");
    let mut s = String::new();
    for &t in sigma {
        let _ = write!(s, "[{:?}", ts[t].outcome);
        for m in &ts[t].mops {
            s.push(' ');
            s.push_str(&mop(m, &row, &tk, &trace));
        }
        s.push(']');
    }
    for &i in sigma {
        for &j in sigma {
            let (a, b) = (&ts[i], &ts[j]);
            let before = a.outcome == OpType::Ok && a.done.is_some_and(|d| d < b.invoke);
            let code = if before {
                1 | u8::from(a.session == b.session) << 1 | u8::from(a.process == b.process) << 2
            } else {
                0
            };
            let _ = write!(s, "{code}");
        }
    }
    s
}

fn mop(
    m: &Mop,
    row: &dyn Fn((u16, u64)) -> usize,
    tk: &dyn Fn(&Token) -> String,
    trace: &dyn Fn(&[Token]) -> String,
) -> String {
    match m {
        Mop::R { tbl, id, out, .. } => {
            format!("r{}={:?}", row((*tbl, *id)), out.as_deref().map(trace))
        }
        Mop::Ap { tbl, id, tok } => format!("ap{}:{}", row((*tbl, *id)), tk(tok)),
        Mop::Mv { tbl, id, tok, attr } => format!("mv{}:{}:{attr}", row((*tbl, *id)), tk(tok)),
        Mop::Del { tbl, id, tok } => format!("del{}:{}", row((*tbl, *id)), tk(tok)),
        Mop::Ins {
            tbl,
            id,
            tok,
            attr,
            wbit,
            grp,
        } => format!("ins{}:{}:{attr}:{wbit}:{grp}", row((*tbl, *id)), tk(tok)),
        Mop::Ups {
            tbl,
            id,
            tok,
            attr,
            wbit,
            grp,
            out,
        } => format!(
            "ups{}:{}:{attr}:{wbit}:{grp}={:?}",
            row((*tbl, *id)),
            tk(tok),
            out.as_deref().map(trace)
        ),
        Mop::Pr { tbl, pred, out, .. } => {
            let rows = out.as_ref().map(|rs| {
                let mut v: Vec<String> = rs
                    .iter()
                    .map(|r| format!("{}:{}:{}", row((*tbl, r.id)), trace(&r.trace), r.attr))
                    .collect();
                v.sort();
                v.join(";")
            });
            format!("pr{tbl}:{pred:?}={rows:?}")
        }
        Mop::Agg {
            tbl,
            pred,
            func,
            out,
        } => format!("agg{tbl}:{pred:?}:{func:?}={out:?}"),
    }
}
