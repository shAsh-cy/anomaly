//! The Anomaly checker: version-order inference, item and predicate
//! dependency inference (SPEC H1 to H8), dependency graph, strongly
//! connected components, witness search, classification and proofs.
//!
//! No I/O, no async; compiles to `wasm32-unknown-unknown`.
#![forbid(unsafe_code)]

mod aggregate;
mod budget;
pub mod check;
mod classify;
mod ctx;
mod edges;
mod findings;
mod graph;
mod internal;
mod item;
mod minimal;
pub mod models;
mod narrate;
mod order;
mod pindex;
mod predicate;
mod proof;
mod report;
mod scc;
mod search;
mod store;
mod text;
mod txn;
mod versions;
mod weights;
mod witness;

pub use budget::Clock;
pub use check::{CheckOptions, check};
pub use models::{MODELS, Model};
pub use narrate::narrate;

/// Test support, not a stable API: the dependency graph of a history.
#[doc(hidden)]
pub mod testing {
    use crate::budget::Timer;
    use anomaly_history::io::History;
    use anomaly_history::{EdgeKind, EdgeSource};

    /// Every graph edge as (from, to, kind, source), sorted.
    pub fn edges(h: &History) -> Vec<(u32, u32, EdgeKind, EdgeSource)> {
        let c = crate::check::infer(&h.ops, &mut Timer::new(None));
        c.e.list
            .iter()
            .map(|e| (e.from, e.to, e.label.kind(), e.source))
            .collect()
    }
}
