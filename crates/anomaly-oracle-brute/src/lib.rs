//! Brute-force completion enumerator: the soundness oracle (SPEC section 7).
//!
//! `decide` answers whether SOME completion of a history is consistent with
//! a model. A completion fixes:
//!
//! 1. which `info` transactions (and invokes with no completion) committed;
//! 2. per row, the chain of applied tokens: the longest observed trace
//!    followed by every ordered selection of the writes nobody observed
//!    (an update or delete of a committed transaction may instead be a
//!    no-op that read a missing row; under read-uncommitted a write of a
//!    transaction that did not commit may or may not have been applied);
//! 3. the exact version read by every item read, upsert, no-op write,
//!    predicate read and aggregate, consistent with the recorded result and
//!    with the transaction's own writes.
//!
//! It then builds Adya's DSG with item and predicate dependencies plus
//! order edges (`dsg.rs`) and checks the model (`model.rs`). The code is
//! written to be checked by reading, not to be fast: explicit enumeration,
//! plain depth-first search, no shared logic with `anomaly-core`.
//!
//! The crate also holds the random adversarial generator (`random`), the
//! bounded exhaustive enumerator (`enumerate`) and the soundness harness
//! (`soundness`).
#![forbid(unsafe_code)]

mod bits;
pub mod build;
mod chain;
pub mod completeness;
mod dsg;
pub mod enumerate;
pub mod model;
pub mod random;
mod search;
mod sites;
pub mod soundness;
pub mod syntax;
mod view;

#[cfg(test)]
mod tests_basic;
#[cfg(test)]
mod tests_gate;
#[cfg(test)]
mod tests_pred;
#[cfg(test)]
mod tests_review;

pub use enumerate::{Bounds, Enumerator};
pub use model::Model;
pub use random::{RandomParams, random_history};
pub use soundness::{FamilyStats, ModelStats, SoundnessStats, soundness_run};

use anomaly_history::io::History;

/// Bounds on the oracle's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OracleLimits {
    /// Most units of search work (commit assignments, partial chains,
    /// chain combinations and read choices) before giving up.
    pub max_completions: u64,
    /// Most transactions in a history the oracle accepts.
    pub max_txns: usize,
}

impl Default for OracleLimits {
    fn default() -> Self {
        OracleLimits {
            max_completions: 2_000_000,
            max_txns: 12,
        }
    }
}

/// The oracle's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OracleVerdict {
    /// Some completion satisfies the model.
    Consistent,
    /// No completion satisfies the model.
    Inconsistent,
    /// The limits were reached before an answer.
    TooLarge,
    /// The model name is not one of `Model::ALL`.
    UnknownModel,
}

/// Decide whether some completion of `h` is consistent with `model`.
///
/// Histories that break the unique-token assumption (two write
/// micro-operations with the same token) are `Inconsistent` with every
/// model: no completion can say which write a read observed.
pub fn decide(h: &History, model: &str, limits: &OracleLimits) -> OracleVerdict {
    let Some(m) = Model::parse(model) else {
        return OracleVerdict::UnknownModel;
    };
    decide_model(h, m, limits)
}

/// As `decide`, with a parsed model.
pub fn decide_model(h: &History, model: Model, limits: &OracleLimits) -> OracleVerdict {
    let facts = view::Facts::new(h);
    search::search(&facts, model, limits)
}

/// Whether some completion explains every recorded result under the read
/// rules of read-uncommitted (the loosest), ignoring every graph
/// condition. `Inconsistent` means no execution of any model could have
/// produced `h`.
pub fn explainable(h: &History, limits: &OracleLimits) -> OracleVerdict {
    let facts = view::Facts::new(h);
    search::search_goal(&facts, search::Goal::Explain, limits)
}
