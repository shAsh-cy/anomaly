//! Post-parse checks of the header and of each operation.

use super::{Limits, ParseError};
use crate::header::Header;
use crate::op::{Mop, Op};

const LIST: &str = "list length";

fn list_ok(line: u64, len: usize, limits: &Limits) -> Result<(), ParseError> {
    if len > limits.max_list {
        return Err(ParseError::Limit { line, what: LIST });
    }
    Ok(())
}

/// Checks list lengths in the header.
pub(super) fn check_header(line: u64, h: &Header, limits: &Limits) -> Result<(), ParseError> {
    list_ok(line, h.tables.len(), limits)?;
    list_ok(line, h.indexed.len(), limits)
}

/// Checks `max_mops`, `max_list` and table indices of one operation.
pub(super) fn check_op(
    line: u64,
    op: &Op,
    header: &Header,
    limits: &Limits,
) -> Result<(), ParseError> {
    if op.txn.len() > limits.max_mops {
        return Err(ParseError::Limit {
            line,
            what: "micro-operations per transaction",
        });
    }
    for mop in &op.txn {
        let tbl = mop.tbl();
        if usize::from(tbl) >= header.tables.len() {
            return Err(ParseError::Malformed {
                line,
                msg: format!(
                    "table index {tbl} out of range ({} tables)",
                    header.tables.len()
                ),
            });
        }
        match mop {
            Mop::R { out: Some(t), .. } | Mop::Ups { out: Some(t), .. } => {
                list_ok(line, t.len(), limits)?;
            }
            Mop::Pr {
                out: Some(rows), ..
            } => {
                list_ok(line, rows.len(), limits)?;
                for row in rows {
                    list_ok(line, row.trace.len(), limits)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}
