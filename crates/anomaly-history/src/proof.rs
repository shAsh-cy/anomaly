//! Structured justifications for dependency edges, rendered by the UI
//! without recomputation (SPEC section 4, proof completeness).

use crate::op::Token;
use crate::pred::Pred;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Dependency edge kind.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "lowercase")]
pub enum EdgeKind {
    /// Write-write.
    Ww,
    /// Write-read.
    Wr,
    /// Read-write (anti-dependency).
    Rw,
    /// Real-time order.
    Realtime,
    /// Process order.
    Process,
    /// Session order.
    Session,
}

/// Whether a data edge came from item or predicate reasoning.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "lowercase")]
pub enum EdgeSource {
    /// Item dependency.
    Item,
    /// Predicate dependency.
    Predicate,
    /// An order edge (real-time, process or session).
    Order,
}

/// Inference rule that produced an edge.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
pub enum RuleId {
    /// Item version order from trace prefixes.
    #[serde(rename = "item-ww")]
    ItemWw,
    /// Item read of a version.
    #[serde(rename = "item-wr")]
    ItemWr,
    /// Item read followed by the next write.
    #[serde(rename = "item-rw")]
    ItemRw,
    /// Predicate read returned the row (H1).
    H1,
    /// Lower bound of the candidate interval (H4).
    #[serde(rename = "H4-lo")]
    H4Lo,
    /// Successor of the upper bound of the candidate interval (H4).
    #[serde(rename = "H4-hi")]
    H4Hi,
    /// Aggregate membership (H6).
    H6,
    /// Upsert read and write (H7).
    H7,
    /// Real-time order.
    Realtime,
    /// Process order.
    Process,
    /// Session order.
    Session,
}

/// One version of a row in a justification. `token` is `None` for `absent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct VersionInfo {
    /// Last token of the version, or null for `absent`.
    #[ts(type = "number | null")]
    pub token: Option<Token>,
    /// Whether this version is the tombstone.
    pub tombstone: bool,
    /// `attr` of the version, if known.
    #[ts(type = "number | null")]
    pub attr: Option<i64>,
    /// Whether the version satisfies the predicate (false for absent and tombstone).
    pub sat: Option<bool>,
    /// Index of the writing transaction, or null for `absent`.
    pub writer: Option<u32>,
}

/// Why an edge exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Justification {
    /// Rule that produced the edge.
    pub rule: RuleId,
    /// Table index, for data edges.
    pub tbl: Option<u16>,
    /// Row primary key, for data edges.
    #[ts(type = "number | null")]
    pub row: Option<u64>,
    /// Predicate, for predicate edges.
    pub pred: Option<Pred>,
    /// The row's known versions in order, for predicate edges.
    pub versions: Vec<VersionInfo>,
    /// Candidate interval `[lo, hi]` as indices into `versions` (H3).
    pub candidates: Option<(u32, u32)>,
    /// The version the edge's read observed, as an index into `versions`.
    pub observed: Option<u32>,
    /// Operation indices that witnessed the facts used.
    #[ts(type = "Array<number>")]
    pub ops: Vec<u64>,
}
