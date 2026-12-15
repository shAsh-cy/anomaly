//! History, report and proof types shared by every Anomaly crate.
//!
//! This crate is a contract: the checker, the runner, the reference engine,
//! the brute-force oracle and the web UI all read and write these types.
//! Changes go through the lead (see `CONTRIBUTING.md`).
#![forbid(unsafe_code)]

pub mod class;
pub mod elle;
pub mod header;
pub mod io;
pub mod op;
pub mod pred;
pub mod project;
pub mod proof;
pub mod report;
pub mod rng;

pub use class::{AnomalyClass, CycleBase, NonCycle, OrderTag};
pub use header::{Family, HISTORY_VERSION, Header};
pub use op::{AggFn, MAX_WBIT, Mop, Op, OpType, PredRow, Token, Trace};
pub use pred::Pred;
pub use proof::{EdgeKind, EdgeSource, Justification, RuleId, VersionInfo};
pub use report::{
    Anomaly, Counts, ModelVerdict, REPORT_VERSION, Report, StageTiming, TxnRef, Verdict,
    WitnessEdge,
};
