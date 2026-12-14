//! Workload driver: client processes with one session each, endpoint
//! hops, budgets, fault profiles, history recording and retention.
#![forbid(unsafe_code)]

pub mod clock;
pub mod error;
pub mod fault;
pub mod ledger;
mod lock;
pub mod preflight;
pub mod recorder;
pub mod retention;
mod run;
pub mod source;
mod worker;

pub use error::RunnerError;
pub use fault::{Fault, FaultEvent, FaultPlan, Nemesis, ProxyNemesis, TimeoutFault};
pub use ledger::CostModel;
pub use recorder::OpCounts;
pub use retention::Retention;
pub use run::{RunConfig, RunSummary, run};
pub use source::{ListAppendSource, Planned, TxnSource};
