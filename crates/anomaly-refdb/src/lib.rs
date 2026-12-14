//! Deterministic reference MVCC engine with replicas and planted bugs
//! (BUILD section 5). The engine emits the client-visible history and,
//! separately, the ground-truth version order.
#![forbid(unsafe_code)]

pub mod mutation;

pub use mutation::Mutation;
