//! Support code for the fuzz targets: a byte-driven structured history
//! generator and the checker-versus-oracle soundness comparison.
//!
//! Kept in a library so the logic has unit tests and so a crash input can
//! be replayed outside libFuzzer (`cargo test` in this crate).
#![forbid(unsafe_code)]

pub mod generate;
pub mod oracle;
