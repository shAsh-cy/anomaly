//! The `Target` contract between the runner and database adapters:
//! sessions that execute micro-operation transactions, capability
//! declarations and load budgets (SPEC section 3.6, BUILD section 6.3).
#![forbid(unsafe_code)]

mod budget;
mod caps;

pub use budget::{Budget, BudgetPeriod, Usage};
pub use caps::{Capabilities, EndpointKind, Isolation, MopKind};

use anomaly_history::Mop;
use std::future::Future;
use std::pin::Pin;

/// A boxed, sendable future, used so that `Target` and `Session` stay
/// object safe at the adapter plugin boundary.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Name of the sentinel table created by `anomaly init`. The runner refuses
/// to run against a database without it.
pub const SENTINEL_TABLE: &str = "anomaly_sentinel";

/// Adapter errors.
#[derive(Debug, thiserror::Error)]
pub enum TargetError {
    /// The sentinel table is missing.
    #[error("sentinel table {SENTINEL_TABLE} not found; run `anomaly init` first")]
    NoSentinel,
    /// The target does not support a micro-operation or level.
    #[error("unsupported by this target: {0}")]
    Unsupported(String),
    /// A hosted URL without TLS.
    #[error("refusing a hosted endpoint without TLS")]
    InsecureEndpoint,
    /// The budget for the current period is spent.
    #[error("budget exhausted: {0}")]
    BudgetExhausted(String),
    /// A connection or driver error. Never contains credentials.
    #[error("connection error: {0}")]
    Connection(String),
}

/// How a transaction ended, from the client's point of view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxnOutcome {
    /// Committed; micro-operations with results filled in.
    Ok(Vec<Mop>),
    /// Definitely not committed.
    Fail {
        /// Driver error text, without credentials.
        error: String,
    },
    /// Unknown outcome (timeout, reset during commit).
    Info {
        /// Driver error text, without credentials.
        error: String,
        /// Results observed before the outcome became unknown.
        partial: Vec<Mop>,
    },
}

/// A client connection to one endpoint.
pub trait Session: Send {
    /// Run one transaction at `level`. Results must be recorded exactly as
    /// the database returned them.
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome>;

    /// Endpoint this session is connected to.
    fn endpoint(&self) -> EndpointKind;
}

/// A database under test.
pub trait Target: Send + Sync {
    /// Stable label used in history headers, for example `postgres`.
    fn name(&self) -> &str;

    /// What the target supports. Unsupported operations are declared here,
    /// never silently skipped.
    fn capabilities(&self) -> &Capabilities;

    /// Load budget for hosted targets; `None` for local targets.
    fn budget(&self) -> Option<&Budget>;

    /// Create workload tables (indexed and unindexed variants) and the sentinel.
    fn init<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>>;

    /// Whether the sentinel table exists.
    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>>;

    /// Open a session on an endpoint.
    fn connect(
        &self,
        endpoint: EndpointKind,
    ) -> BoxFuture<'_, Result<Box<dyn Session>, TargetError>>;

    /// Drop workload tables at the end of a run.
    fn teardown<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>>;
}
