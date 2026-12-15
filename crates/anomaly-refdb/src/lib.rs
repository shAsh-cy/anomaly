//! Deterministic reference MVCC engine with replicas and planted bugs
//! (BUILD section 5). The engine emits the client-visible history and,
//! separately, the ground truth: per-row version orders, which
//! transactions committed, and the exact version set of every read.
//!
//! The engine is a step-level state machine ([`Engine`]): one action is one
//! micro-operation, one commit, one deadlock-victim abort or one replica
//! apply. [`run`] drives it with a seeded scheduler; [`explore`] visits
//! every execution of small fixed programs. Nothing depends on time,
//! threads or hash-map order (R4).
#![forbid(unsafe_code)]

mod config;
mod decimal;
mod dirty;
mod drive;
mod engine;
mod hooks;
mod level;
mod lockplan;
mod locks;
pub mod mutation;
mod reads;
mod replica;
mod ssi;
mod store;
mod truth;
mod txn;
mod view;
mod writes;

pub use config::{ClientTxn, Endpoint, EngineConfig, Knobs, Level};
pub use drive::{ExploreOptions, explore, explore_with, run, run_with_setup};
pub use engine::{Action, Engine, Fate};
pub use mutation::Mutation;
pub use store::{RowKey, TxnId};
pub use truth::{GroundTruth, ReadTruth, Seen, TxnTruth, VersionTruth};
