//! The first line of a history file.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Current history format version.
pub const HISTORY_VERSION: u32 = 2;

/// Workload family (SPEC section 3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Family {
    /// Growth: inserts, appends, monotone moves, `attr >= a`.
    A,
    /// Shrink: pre-inserted rows, deletes, `attr <= b`.
    B,
    /// Bounded: arbitrary moves and `BETWEEN`.
    C,
    /// Item only: Elle list-append.
    D,
    /// Sessions over A or D with endpoint hops.
    E,
}

/// History header: `{"v":2,"workload":...,"tables":[...],"indexed":[...],"target":...,"seed":...}`,
/// with an optional `"profile"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Header {
    /// Format version, currently 2 (ADR 0013: per-group weights).
    pub v: u32,
    /// Workload family that produced the history.
    pub workload: Family,
    /// Table names used by the history.
    pub tables: Vec<String>,
    /// The subset of `tables` that carry a secondary index on `attr`.
    pub indexed: Vec<String>,
    /// Target label, for example `postgres-rr` or `refdb-si`.
    pub target: String,
    /// Generator seed.
    #[ts(type = "number")]
    pub seed: u64,
    /// Workload profile within the family, for example `skew` (`A-skew`);
    /// absent for the family's default mix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub profile: Option<String>,
}
