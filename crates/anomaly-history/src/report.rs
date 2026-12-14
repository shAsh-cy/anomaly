//! Checker report (CLI section 10).

use crate::class::AnomalyClass;
use crate::proof::{EdgeKind, EdgeSource, Justification};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Current report format version.
pub const REPORT_VERSION: u32 = 1;

/// Per-model outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// No anomaly the model forbids was found.
    Consistent,
    /// An anomaly the model forbids was found.
    Inconsistent,
    /// The search budget ran out first.
    Unknown,
}

/// Verdict for one consistency model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ModelVerdict {
    /// Model name, for example `snapshot-isolation`.
    pub model: String,
    /// Outcome.
    pub verdict: Verdict,
    /// Ids of anomalies the model forbids.
    pub anomalies: Vec<u32>,
}

/// One edge of a witness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct WitnessEdge {
    /// Source transaction index.
    pub from: u32,
    /// Target transaction index.
    pub to: u32,
    /// Edge kind.
    pub kind: EdgeKind,
    /// Item, predicate or order.
    pub source: EdgeSource,
    /// Structured proof.
    pub proof: Justification,
}

/// A transaction mentioned in a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct TxnRef {
    /// Transaction index (dense, assigned by the checker).
    pub txn: u32,
    /// Process.
    pub process: u32,
    /// Session.
    pub session: u32,
    /// Index of the invoke operation.
    #[ts(type = "number")]
    pub invoke: u64,
    /// Index of the completion operation, if any.
    #[ts(type = "number | null")]
    pub complete: Option<u64>,
}

/// A reported anomaly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Anomaly {
    /// Id unique within the report.
    pub id: u32,
    /// Class.
    pub class: AnomalyClass,
    /// Elle-style class name.
    pub name: String,
    /// Transactions involved, in cycle order for cycles.
    pub txns: Vec<TxnRef>,
    /// Witness edges, in cycle order for cycles.
    pub edges: Vec<WitnessEdge>,
    /// Plain-text detail for non-cycle anomalies.
    pub detail: String,
}

/// Time spent in one pipeline stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct StageTiming {
    /// Stage name.
    pub stage: String,
    /// Nanoseconds.
    #[ts(type = "number")]
    pub nanos: u64,
}

/// Size counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Counts {
    /// Operations read.
    #[ts(type = "number")]
    pub ops: u64,
    /// Transactions.
    #[ts(type = "number")]
    pub txns: u64,
    /// Graph edges.
    #[ts(type = "number")]
    pub edges: u64,
    /// Predicate edges.
    #[ts(type = "number")]
    pub predicate_edges: u64,
    /// Strongly connected components with more than one node.
    #[ts(type = "number")]
    pub sccs: u64,
}

/// Checker output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Report {
    /// Format version.
    pub v: u32,
    /// Verdict per requested model.
    pub models: Vec<ModelVerdict>,
    /// Weakest model the history is inconsistent with, if any.
    pub weakest_ruled_out: Option<String>,
    /// Anomalies found.
    pub anomalies: Vec<Anomaly>,
    /// Stage timings.
    pub timings: Vec<StageTiming>,
    /// Sizes.
    pub counts: Counts,
    /// Whether the cycle-search budget ran out.
    pub budget_exhausted: bool,
}
