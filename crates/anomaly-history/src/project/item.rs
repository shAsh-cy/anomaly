//! Item projection: any history to a single-table list-append history.
//!
//! Every op maps to exactly one op (possibly with an empty transaction),
//! so op indices, processes, sessions, types, times, endpoints and errors
//! are kept. Micro-operations map as follows:
//!
//! - `ins`, `ap`, `mv`, `del` become `ap` of their token. A delete's
//!   tombstone token becomes an append no read will show, which is an
//!   unobserved write and therefore sound.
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
    let ops = h
        .ops
        .iter()
        .map(|op| {
            let mut txn = Vec::with_capacity(op.txn.len());
            for m in &op.txn {
                project_mop(m, &deleted, &mut txn);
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
        ..elle::elle_header()
    };
    Ok(History { header, ops })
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
