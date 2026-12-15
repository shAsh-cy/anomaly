//! Import and export of Elle list-append histories.
//!
//! # Import
//!
//! [`import_edn`] reads Jepsen EDN: operation maps one after another (often
//! one per line) or wrapped in a single vector. [`import_json`] reads the
//! elle-cli JSON form: one object per line, or a JSON array of objects.
//! Both produce a family D [`History`] with one table, `elle`, target
//! `elle` and seed 0.
//!
//! Operations whose `:process` is not an integer (for example `:nemesis`)
//! or whose `:f` is present and not `:txn` are skipped. An operation
//! without `:f` is read as a transaction when its `:value` is a vector of
//! micro-operations, as elle-cli's list-append checker does (it never reads
//! `:f`; elle-cli's own test histories have none); any other operation
//! without `:f` is an error. The remaining operations get
//! dense indices from 0 in input order; the original `:index` is only used
//! in error messages. `session` equals `process`, a missing `:time` is 0.
//!
//! Each Elle key becomes row `id = key` of table 0 and must be a
//! non-negative integer. `[:append k v]` becomes `ap(0, k, tok)`.
//! `[:r k vs]` becomes `r(0, k)` with `out` null on invocations, null for
//! a `nil` result of a `fail` or `info` completion, `[]` for a `nil` result
//! of an `ok` completion, and the mapped trace otherwise.
//!
//! # Tokens
//!
//! Elle values are unique per key, but tokens must be unique across the
//! whole history. If every appended and read value is a non-negative
//! integer and no value occurs under two keys, the values are used as
//! tokens directly. Otherwise every `(key, value)` pair is interned to
//! tokens 1, 2, 3, ... in order of first appearance in the history
//! (appended values and completion reads alike; a read value that no
//! append wrote gets a token of its own). Both rules are deterministic.
//!
//! # Why the first append is not an insert
//!
//! Every append becomes `ap`, never `ins`, even the first one to a key.
//! Which append comes first in a key's version order is only known after
//! checking, from the reads. Making the first-invoked append an `ins`
//! would make the checker report a lifecycle violation whenever the
//! database orders a concurrent, later-invoked append first, which Elle
//! (correctly) accepts. Plain appends keep the import sound.
//!
//! # Limits
//!
//! [`Limits`] bounds the input: `max_bytes` (input size), `max_depth`
//! (collection nesting, capped at [`DEPTH_CAP`]), `max_list` (elements of
//! any nested collection), `max_ops` (imported operations; at most twice
//! as many top-level forms, skipped ones included) and `max_mops`
//! (micro-operations per transaction). The EDN reader uses an explicit
//! stack, so no input drives recursion.

mod build;
mod edn;
mod event;
mod export;
mod json;
#[cfg(test)]
mod json_memory;
mod lex;

#[cfg(test)]
mod tests;

pub use export::export_edn;

pub(crate) use build::elle_header;

use crate::io::{History, Limits};

/// Hard cap on collection nesting, whatever `Limits::max_depth` says.
pub const DEPTH_CAP: usize = 128;

/// Errors of Elle import and export.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ElleError {
    /// The input is not valid EDN or JSON.
    #[error("line {line}: {msg}")]
    Syntax {
        /// 1-based line of the error.
        line: u64,
        /// Description.
        msg: String,
    },
    /// A limit was exceeded.
    #[error("limit exceeded: {what}")]
    Limit {
        /// Which limit.
        what: &'static str,
    },
    /// An operation has an unexpected shape.
    #[error("{}operation {pos} of the input: {msg}", at_line(*.line))]
    Shape {
        /// 0-based position among the input's top-level operations.
        pos: u64,
        /// 1-based line where the operation starts, when known (not for
        /// elements of a JSON array).
        line: Option<u64>,
        /// Description.
        msg: String,
    },
    /// The history cannot be expressed as an Elle list-append history.
    #[error("op {index}: {msg}")]
    Export {
        /// Index of the offending operation.
        index: u64,
        /// Description.
        msg: String,
    },
}

fn at_line(line: Option<u64>) -> String {
    line.map_or_else(String::new, |l| format!("line {l}: "))
}

fn bounds(input: &str, limits: &Limits) -> Result<edn::Bounds, ElleError> {
    if input.len() as u64 > limits.max_bytes {
        return Err(ElleError::Limit { what: "file size" });
    }
    Ok(edn::Bounds {
        depth: limits.max_depth.min(DEPTH_CAP),
        list: limits.max_list,
        top: usize::try_from(limits.max_ops.saturating_mul(2)).unwrap_or(usize::MAX),
    })
}

/// Imports an Elle EDN history.
pub fn import_edn(input: &str, limits: &Limits) -> Result<History, ElleError> {
    let (forms, starts) = edn::parse_located(input, bounds(input, limits)?)?;
    let events = event::events(&forms, input, &|| starts.clone(), limits)?;
    Ok(build::build(events))
}

/// Imports an elle-cli JSON history (JSONL or a JSON array).
pub fn import_json(input: &str, limits: &Limits) -> Result<History, ElleError> {
    let forms = json::parse_located(input, bounds(input, limits)?)?;
    let events = event::events(&forms, input, &|| json::starts(input), limits)?;
    Ok(build::build(events))
}
