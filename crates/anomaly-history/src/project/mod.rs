//! Projections of a history for external checkers.
//!
//! Both projections map every row `(tbl, id)` to the key `id`. That is only
//! sound when one table is used or the ids used across tables are
//! disjoint; otherwise they fail with [`ProjectError::KeyCollision`]
//! rather than merge two rows into one key.
//!
//! Both drop information the target model cannot express (predicates,
//! aggregates, `attr`, locks). Dropping observations can only hide
//! anomalies, never create them, with one exception handled explicitly: an
//! item read that returned `[]` on a row that is deleted anywhere in the
//! history is dropped, because `[]` may be the tombstone, and neither a
//! list nor a register can express a version after which the row is
//! empty again. Keeping it would let an external checker report a read of
//! the initial state that did not happen.
//!
//! - [`item_projection`]: a single-table list-append history (family D),
//!   for Elle and adya.
//! - [`register_projection`]: read/write registers per key, for AWDIT,
//!   Plume and `PolySI`, with [`write_register_text`] as a plain text dump.

mod item;
mod register;

#[cfg(test)]
mod tests;

pub use item::item_projection;
pub use register::{
    RegOp, RegOutcome, RegTxn, RegisterHistory, register_projection, write_register_text,
};

use crate::io::History;
use crate::op::Mop;
use std::collections::{BTreeMap, BTreeSet};

/// Projection errors.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProjectError {
    /// The same row id is used in two tables, so ids cannot serve as keys.
    #[error("row id {id} of table {tbl} is also used in another table")]
    KeyCollision {
        /// Table of the second use.
        tbl: u16,
        /// Row id.
        id: u64,
    },
    /// A completion has no pending invocation of the same process.
    #[error("op {index}: completion without a pending invocation")]
    UnmatchedCompletion {
        /// Index of the completion.
        index: u64,
    },
}

/// Checks that every row id names rows of one table only.
fn check_keys(h: &History) -> Result<(), ProjectError> {
    let mut owner: BTreeMap<u64, u16> = BTreeMap::new();
    let mut claim = |tbl: u16, id: u64| {
        let t = *owner.entry(id).or_insert(tbl);
        if t == tbl {
            Ok(())
        } else {
            Err(ProjectError::KeyCollision { tbl, id })
        }
    };
    for op in &h.ops {
        for m in &op.txn {
            match m {
                Mop::R { tbl, id, .. }
                | Mop::Ap { tbl, id, .. }
                | Mop::Mv { tbl, id, .. }
                | Mop::Ins { tbl, id, .. }
                | Mop::Del { tbl, id, .. }
                | Mop::Ups { tbl, id, .. } => claim(*tbl, *id)?,
                Mop::Pr { tbl, out, .. } => {
                    for row in out.iter().flatten() {
                        claim(*tbl, row.id)?;
                    }
                }
                Mop::Agg { .. } => {}
            }
        }
    }
    Ok(())
}

/// Rows with a delete anywhere in the history.
fn deleted_rows(h: &History) -> BTreeSet<(u16, u64)> {
    h.ops
        .iter()
        .flat_map(|op| &op.txn)
        .filter_map(|m| match m {
            Mop::Del { tbl, id, .. } => Some((*tbl, *id)),
            _ => None,
        })
        .collect()
}
