//! JSONL history reading and writing with input limits (`THREAT_MODEL`:
//! untrusted histories).
//!
//! The reader streams: it reads one physical line at a time, never holds
//! more than `max_line` bytes of a line, and checks every [`Limits`] field
//! before or right after handing a line to `serde_json`. Line numbers in
//! errors are 1-based physical line numbers, counting the header and blank
//! lines (blank lines are skipped). No input makes the reader panic.

mod check;
mod depth;
mod lines;

#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod tests;

use crate::header::{HISTORY_VERSION, Header};
use crate::op::Op;
use serde::de::DeserializeOwned;
use std::io::BufRead;

pub(crate) use depth::depth_exceeds;

/// Caps applied to untrusted input. Every limit returns an error, never a panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum input size in bytes.
    pub max_bytes: u64,
    /// Maximum length of one line in bytes.
    pub max_line: usize,
    /// Maximum number of operations.
    pub max_ops: u64,
    /// Maximum micro-operations per transaction.
    pub max_mops: usize,
    /// Maximum length of any list (traces, returned rows).
    pub max_list: usize,
    /// Maximum JSON nesting depth.
    pub max_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_bytes: 50 * 1024 * 1024,
            max_line: 1024 * 1024,
            max_ops: 2_000_000,
            max_mops: 64,
            max_list: 100_000,
            max_depth: 16,
        }
    }
}

/// A history: header and operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    /// Header line.
    pub header: Header,
    /// Operations in file order.
    pub ops: Vec<Op>,
}

/// Parse errors carry the 1-based physical line number.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    /// Input is empty or has no header.
    #[error("missing header line")]
    MissingHeader,
    /// A limit was exceeded.
    #[error("line {line}: limit exceeded: {what}")]
    Limit {
        /// Line number.
        line: u64,
        /// Which limit.
        what: &'static str,
    },
    /// Malformed JSON, invalid UTF-8 or an unexpected shape.
    #[error("line {line}: {msg}")]
    Malformed {
        /// Line number.
        line: u64,
        /// Description.
        msg: String,
    },
    /// The underlying reader failed.
    #[error("line {line}: read error: {msg}")]
    Io {
        /// Line number being read when the error occurred.
        line: u64,
        /// Error text.
        msg: String,
    },
}

/// Parse a JSONL history held in memory.
pub fn read_history(input: &str, limits: &Limits) -> Result<History, ParseError> {
    read_history_from(input.as_bytes(), limits)
}

/// Parse a JSONL history from a reader, one line at a time.
///
/// A line longer than `max_line` is rejected after reading at most
/// `max_line` bytes of it plus one buffer fill.
pub fn read_history_from<R: BufRead>(r: R, limits: &Limits) -> Result<History, ParseError> {
    let mut lines = lines::LineReader::new(r, limits);
    let mut buf = Vec::new();
    let header = loop {
        match lines.next_line(&mut buf)? {
            None => return Err(ParseError::MissingHeader),
            Some(line) if !is_blank(&buf) => break parse_header(line, &buf, limits)?,
            Some(_) => {}
        }
    };
    let mut ops = Vec::new();
    while let Some(line) = lines.next_line(&mut buf)? {
        if is_blank(&buf) {
            continue;
        }
        if ops.len() as u64 >= limits.max_ops {
            return Err(ParseError::Limit {
                line,
                what: "operation count",
            });
        }
        let op: Op = parse_line(line, &buf, limits)?;
        check::check_op(line, &op, &header, limits)?;
        ops.push(op);
    }
    Ok(History { header, ops })
}

fn is_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_whitespace)
}

fn parse_header(line: u64, bytes: &[u8], limits: &Limits) -> Result<Header, ParseError> {
    let header: Header = parse_line(line, bytes, limits)?;
    if header.v != HISTORY_VERSION {
        return Err(ParseError::Malformed {
            line,
            msg: format!(
                "unsupported history version {} (expected {HISTORY_VERSION})",
                header.v
            ),
        });
    }
    check::check_header(line, &header, limits)?;
    Ok(header)
}

fn parse_line<T: DeserializeOwned>(
    line: u64,
    bytes: &[u8],
    limits: &Limits,
) -> Result<T, ParseError> {
    let text = std::str::from_utf8(bytes).map_err(|e| ParseError::Malformed {
        line,
        msg: format!("invalid UTF-8: {e}"),
    })?;
    if depth_exceeds(bytes, limits.max_depth) {
        return Err(ParseError::Limit {
            line,
            what: "nesting depth",
        });
    }
    serde_json::from_str(text).map_err(|e| ParseError::Malformed {
        line,
        msg: e.to_string(),
    })
}

/// Write a history as JSONL.
pub fn write_history(h: &History) -> String {
    let mut out = String::new();
    // Serialising these plain data types cannot fail.
    out.push_str(&serde_json::to_string(&h.header).unwrap_or_default());
    out.push('\n');
    for op in &h.ops {
        out.push_str(&serde_json::to_string(op).unwrap_or_default());
        out.push('\n');
    }
    out
}
