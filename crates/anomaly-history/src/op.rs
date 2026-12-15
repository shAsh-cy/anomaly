//! Operations and micro-operations (SPEC section 3.2).
//!
//! A history is a header line followed by operations in the Jepsen
//! lifecycle: an `invoke` line, later followed by an `ok`, `fail` or `info`
//! line from the same process. Result fields are `null` on invocations and
//! on micro-operations whose result is unknown.

use crate::pred::Pred;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Largest weight exponent: weights are distinct powers of two within one
/// `(table, grp)`, so a group holds at most 63 rows and every sum fits in a
/// signed 64-bit integer (ADR 0013).
pub const MAX_WBIT: u32 = 62;

/// A globally unique write token. Every write to a row appends one.
pub type Token = u64;

/// The ordered tokens of a row version. The empty trace is a missing row
/// (either `absent` before insert or `tombstone` after delete).
pub type Trace = Vec<Token>;

/// Jepsen operation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum OpType {
    /// The client sent the transaction.
    Invoke,
    /// The transaction committed.
    Ok,
    /// The transaction definitely did not commit.
    Fail,
    /// The outcome is unknown.
    Info,
}

/// One row returned by a predicate read.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
pub struct PredRow {
    /// Primary key.
    #[ts(type = "number")]
    pub id: u64,
    /// Trace of the version read.
    #[ts(type = "Array<number>")]
    pub trace: Trace,
    /// `attr` of the version read.
    #[ts(type = "number")]
    pub attr: i64,
}

/// Aggregate function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum AggFn {
    /// `COUNT(*)`.
    Count,
    /// `SUM(w)` where every row's `w` is a distinct power of two.
    Sum,
}

/// A micro-operation. `tbl` is an index into the header's `tables`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "f", rename_all = "lowercase")]
pub enum Mop {
    /// Item read by primary key; `lock` is `FOR UPDATE`. Result: the trace
    /// read, `[]` when no row was returned.
    R {
        /// Table index.
        tbl: u16,
        /// Primary key.
        #[ts(type = "number")]
        id: u64,
        /// `SELECT ... FOR UPDATE`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        lock: bool,
        /// Trace read, or null if unknown.
        #[ts(type = "Array<number> | null")]
        out: Option<Trace>,
    },
    /// Append a token; `attr` unchanged.
    Ap {
        /// Table index.
        tbl: u16,
        /// Primary key.
        #[ts(type = "number")]
        id: u64,
        /// Token appended.
        #[ts(type = "number")]
        tok: Token,
    },
    /// Append a token and set `attr`.
    Mv {
        /// Table index.
        tbl: u16,
        /// Primary key.
        #[ts(type = "number")]
        id: u64,
        /// Token appended.
        #[ts(type = "number")]
        tok: Token,
        /// New `attr`.
        #[ts(type = "number")]
        attr: i64,
    },
    /// Insert a row whose trace is `[tok]`; `w` is `2^wbit`, distinct within
    /// the row's table and `grp`, with `wbit` at most [`MAX_WBIT`].
    Ins {
        /// Table index.
        tbl: u16,
        /// Primary key.
        #[ts(type = "number")]
        id: u64,
        /// Insert token.
        #[ts(type = "number")]
        tok: Token,
        /// Initial `attr`.
        #[ts(type = "number")]
        attr: i64,
        /// Exponent of the row weight.
        wbit: u32,
        /// Partition label, fixed for the row's life.
        grp: i16,
    },
    /// Delete the row; `tok` names the tombstone version.
    Del {
        /// Table index.
        tbl: u16,
        /// Primary key.
        #[ts(type = "number")]
        id: u64,
        /// Tombstone token.
        #[ts(type = "number")]
        tok: Token,
    },
    /// Predicate read; `lock` is `FOR UPDATE`.
    Pr {
        /// Table index.
        tbl: u16,
        /// Predicate.
        pred: Pred,
        /// `SELECT ... FOR UPDATE`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        lock: bool,
        /// Rows returned, or null if unknown.
        out: Option<Vec<PredRow>>,
    },
    /// Aggregate under a predicate, which must carry `grp` (ADR 0013). The
    /// value is a decimal string; a correct `SUM(w)` is below 2^63.
    Agg {
        /// Table index.
        tbl: u16,
        /// Predicate.
        pred: Pred,
        /// Function.
        func: AggFn,
        /// Decimal result, or null if unknown.
        out: Option<String>,
    },
    /// `INSERT ... ON CONFLICT (id) DO UPDATE` appending `tok`, with
    /// `RETURNING trace`. On insert the row gets `attr`, `wbit` and `grp`.
    Ups {
        /// Table index.
        tbl: u16,
        /// Primary key.
        #[ts(type = "number")]
        id: u64,
        /// Token appended.
        #[ts(type = "number")]
        tok: Token,
        /// `attr` used if the row is inserted.
        #[ts(type = "number")]
        attr: i64,
        /// Weight exponent used if the row is inserted.
        wbit: u32,
        /// Partition label used if the row is inserted.
        grp: i16,
        /// Trace after the write, or null if unknown.
        #[ts(type = "Array<number> | null")]
        out: Option<Trace>,
    },
}

impl Mop {
    /// Table index of the micro-operation.
    pub fn tbl(&self) -> u16 {
        match self {
            Mop::R { tbl, .. }
            | Mop::Ap { tbl, .. }
            | Mop::Mv { tbl, .. }
            | Mop::Ins { tbl, .. }
            | Mop::Del { tbl, .. }
            | Mop::Pr { tbl, .. }
            | Mop::Agg { tbl, .. }
            | Mop::Ups { tbl, .. } => *tbl,
        }
    }

    /// The token written, for write micro-operations.
    pub fn written_token(&self) -> Option<Token> {
        match self {
            Mop::Ap { tok, .. }
            | Mop::Mv { tok, .. }
            | Mop::Ins { tok, .. }
            | Mop::Del { tok, .. }
            | Mop::Ups { tok, .. } => Some(*tok),
            Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => None,
        }
    }
}

/// One line of a history after the header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Op {
    /// Position in the history, from 0.
    #[ts(type = "number")]
    pub index: u64,
    /// Client process (one outstanding transaction at a time).
    pub process: u32,
    /// Session; a session may span processes and endpoints.
    pub session: u32,
    /// Lifecycle step.
    #[serde(rename = "type")]
    pub kind: OpType,
    /// Monotonic client time in nanoseconds.
    #[ts(type = "number")]
    pub time: u64,
    /// Micro-operations.
    pub txn: Vec<Mop>,
    /// Endpoint label, for session hops (primary, replica, pooler).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub endpoint: Option<String>,
    /// Error text on `fail` or `info`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mop_accessors_and_wire_format() {
        let p = Pred {
            lo: Some(1),
            hi: None,
            grp: None,
        };
        let mops = [
            Mop::R {
                tbl: 0,
                id: 1,
                lock: false,
                out: Some(vec![]),
            },
            Mop::Ap {
                tbl: 1,
                id: 1,
                tok: 7,
            },
            Mop::Mv {
                tbl: 2,
                id: 1,
                tok: 8,
                attr: 3,
            },
            Mop::Ins {
                tbl: 3,
                id: 2,
                tok: 9,
                attr: 0,
                wbit: 1,
                grp: 0,
            },
            Mop::Del {
                tbl: 4,
                id: 2,
                tok: 10,
            },
            Mop::Pr {
                tbl: 5,
                pred: p,
                lock: true,
                out: None,
            },
            Mop::Agg {
                tbl: 6,
                pred: p,
                func: AggFn::Sum,
                out: Some("6".into()),
            },
            Mop::Ups {
                tbl: 7,
                id: 3,
                tok: 11,
                attr: 0,
                wbit: 2,
                grp: 0,
                out: None,
            },
        ];
        let tbls: Vec<u16> = mops.iter().map(Mop::tbl).collect();
        assert_eq!(tbls, (0..8).collect::<Vec<u16>>());
        let toks: Vec<_> = mops.iter().map(Mop::written_token).collect();
        assert_eq!(
            toks,
            [
                None,
                Some(7),
                Some(8),
                Some(9),
                Some(10),
                None,
                None,
                Some(11)
            ]
        );
        let j = serde_json::to_string(&mops[0]).unwrap();
        assert_eq!(j, r#"{"f":"r","tbl":0,"id":1,"out":[]}"#);
        let back: Mop =
            serde_json::from_str(r#"{"f":"pr","tbl":5,"pred":{"lo":1},"lock":true,"out":null}"#)
                .unwrap();
        assert_eq!(back, mops[5]);
    }
}
