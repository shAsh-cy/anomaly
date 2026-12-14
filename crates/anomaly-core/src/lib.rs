//! The Anomaly checker: version-order inference, item and predicate
//! dependency inference (SPEC H1 to H8), dependency graph, strongly
//! connected components, witness search, classification and proofs.
//!
//! No I/O, no async; compiles to `wasm32-unknown-unknown`.
#![forbid(unsafe_code)]

pub mod check;
pub mod models;

pub use models::{MODELS, Model};
