//! Item projection: any history to a single-table list-append history.
//!
//! Every op maps to exactly one op (possibly with an empty transaction),
//! so op indices, processes, sessions, types, times, endpoints and errors
//! are kept. Micro-operations map as follows:
//!
//! - `ins`, `ap`, `mv`, `del` become `ap` of their token, but only writes
//!   known to have taken effect: an append always applies in list-append,
//!   while an `ap`, `mv` or `del` of a missing row changes nothing. A write
//!   is kept when it is an `ins`, when some read shows its token, or when
//!   the same transaction already made the row live (an earlier `ins` or
//!   `ups`, or an earlier kept `ap` or `mv`, with no own `del` since); the
//!   row is then locked and the write applies. Other writes are dropped,
//!   which can only hide anomalies. A delete's tombstone token becomes an
//!   append no read will show, which is an unobserved write and therefore
//!   sound.
//! - `ups` becomes `ap` of its token, followed by `r` of the row with the
//!   upsert's result when that result is known.
//! - `r` stays `r` (without `lock`), except that `r` returning `[]` on a
//!   deleted row is dropped (see the module docs of `project`).
//! - `pr` becomes one `r` per returned row with that row's trace; rows not
//!   returned and unknown results produce nothing.
//! - `agg` is dropped.

use super::{ProjectError, check_keys, deleted_rows};
use crate::elle;
use crate::header::Header;
use crate::io::History;
use crate::op::{Mop, Op, Trace};
use std::collections::BTreeSet;

/// Projects `h` onto a family D, single-table list-append history.
pub fn item_projection(h: &History) -> Result<History, ProjectError> {
    check_keys(h)?;
    let deleted = deleted_rows(h);
    let seen = observed_tokens(h);
    let ops = h
        .ops
        .iter()
        .map(|op| {
            let mut txn = Vec::with_capacity(op.txn.len());
            let mut live: BTreeSet<(u16, u64)> = BTreeSet::new();
            for m in &op.txn {
                if applies(m, &seen, &mut live) {
                    project_mop(m, &deleted, &mut txn);
                }
            }
            Op {
                index: op.index,
                process: op.process,
                session: op.session,
                kind: op.kind,
                time: op.time,
                txn,
                endpoint: op.endpoint.clone(),
                error: op.error.clone(),
            }
        })
        .collect();
    let header = Header {
        target: h.header.target.clone(),
        seed: h.header.seed,
        profile: h.header.profile.clone(),
        ..elle::elle_header()
    };
    Ok(History { header, ops })
}

/// Tokens some read result shows.
fn observed_tokens(h: &History) -> BTreeSet<u64> {
    let mut seen = BTreeSet::new();
    for m in h.ops.iter().flat_map(|o| &o.txn) {
        match m {
            Mop::R { out: Some(t), .. } | Mop::Ups { out: Some(t), .. } => seen.extend(t),
            Mop::Pr {
                out: Some(rows), ..
            } => {
                seen.extend(rows.iter().flat_map(|r| &r.trace));
            }
            _ => {}
        }
    }
    seen
}

/// Whether `m` is kept: not a write, or a write known to take effect.
/// `live` holds the rows the transaction has made live so far.
fn applies(m: &Mop, seen: &BTreeSet<u64>, live: &mut BTreeSet<(u16, u64)>) -> bool {
    match *m {
        Mop::Ins { tbl, id, .. } | Mop::Ups { tbl, id, .. } => {
            live.insert((tbl, id));
            true
        }
        Mop::Ap { tbl, id, tok } | Mop::Mv { tbl, id, tok, .. } => {
            let keep = seen.contains(&tok) || live.contains(&(tbl, id));
            if keep {
                live.insert((tbl, id));
            }
            keep
        }
        Mop::Del { tbl, id, tok } => {
            let keep = seen.contains(&tok) || live.contains(&(tbl, id));
            live.remove(&(tbl, id));
            keep
        }
        Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => true,
    }
}

fn read(id: u64, out: Option<Trace>) -> Mop {
    Mop::R {
        tbl: 0,
        id,
        lock: false,
        out,
    }
}

fn project_mop(m: &Mop, deleted: &BTreeSet<(u16, u64)>, txn: &mut Vec<Mop>) {
    let maybe_tombstone =
        |tbl: u16, id: u64, t: &Trace| t.is_empty() && deleted.contains(&(tbl, id));
    match m {
        Mop::Ap { id, tok, .. }
        | Mop::Ins { id, tok, .. }
        | Mop::Mv { id, tok, .. }
        | Mop::Del { id, tok, .. } => txn.push(Mop::Ap {
            tbl: 0,
            id: *id,
            tok: *tok,
        }),
        Mop::Ups { id, tok, out, .. } => {
            txn.push(Mop::Ap {
                tbl: 0,
                id: *id,
                tok: *tok,
            });
            if let Some(t) = out {
                txn.push(read(*id, Some(t.clone())));
            }
        }
        Mop::R { tbl, id, out, .. } => {
            if !out.as_ref().is_some_and(|t| maybe_tombstone(*tbl, *id, t)) {
                txn.push(read(*id, out.clone()));
            }
        }
        Mop::Pr { tbl, out, .. } => {
            for row in out.iter().flatten() {
                if !maybe_tombstone(*tbl, row.id, &row.trace) {
                    txn.push(read(row.id, Some(row.trace.clone())));
                }
            }
        }
        Mop::Agg { .. } => {}
    }
}
