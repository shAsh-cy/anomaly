//! JSONL history reading and writing with input limits (`THREAT_MODEL`:
//! untrusted histories). Phase 0 stub of the public API; the streaming,
//! limit-enforcing implementation is owned by the checker workstream.

use crate::header::Header;
use crate::op::Op;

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

/// Parse errors carry the 1-based line number.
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
    /// Malformed JSON or an unexpected shape.
    #[error("line {line}: {msg}")]
    Malformed {
        /// Line number.
        line: u64,
        /// Description.
        msg: String,
    },
}

/// Parse a JSONL history.
pub fn read_history(input: &str, limits: &Limits) -> Result<History, ParseError> {
    if input.len() as u64 > limits.max_bytes {
        return Err(ParseError::Limit {
            line: 0,
            what: "file size",
        });
    }
    let mut lines = input
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let (_, first) = lines.next().ok_or(ParseError::MissingHeader)?;
    let header: Header = serde_json::from_str(first).map_err(|e| ParseError::Malformed {
        line: 1,
        msg: e.to_string(),
    })?;
    let mut ops = Vec::new();
    for (i, l) in lines {
        let line = i as u64 + 1;
        if l.len() > limits.max_line {
            return Err(ParseError::Limit {
                line,
                what: "line length",
            });
        }
        let op: Op = serde_json::from_str(l).map_err(|e| ParseError::Malformed {
            line,
            msg: e.to_string(),
        })?;
        ops.push(op);
    }
    Ok(History { header, ops })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_errors() {
        let text = concat!(
            r#"{"v":1,"workload":"d","tables":["t"],"indexed":[],"target":"x","seed":1}"#,
            "\n",
            r#"{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{"f":"ap","tbl":0,"id":1,"tok":5}]}"#,
            "\n"
        );
        let h = read_history(text, &Limits::default()).unwrap();
        assert_eq!(h.ops.len(), 1);
        assert_eq!(write_history(&h), text);
        assert_eq!(
            read_history("", &Limits::default()),
            Err(ParseError::MissingHeader)
        );
        let bad = format!("{}\n{{nope\n", text.lines().next().unwrap());
        assert!(matches!(
            read_history(&bad, &Limits::default()),
            Err(ParseError::Malformed { line: 2, .. })
        ));
        let tiny = Limits {
            max_bytes: 3,
            ..Limits::default()
        };
        assert!(matches!(
            read_history(text, &tiny),
            Err(ParseError::Limit { .. })
        ));
        let short = Limits {
            max_line: 10,
            ..Limits::default()
        };
        assert!(matches!(
            read_history(text, &short),
            Err(ParseError::Limit { line: 2, .. })
        ));
        assert!(read_history("{}", &Limits::default()).is_err());
    }
}
