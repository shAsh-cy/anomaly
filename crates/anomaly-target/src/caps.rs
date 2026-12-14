//! Capability declarations.

use serde::{Deserialize, Serialize};

/// Isolation level requested for a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Isolation {
    /// READ UNCOMMITTED.
    ReadUncommitted,
    /// READ COMMITTED.
    ReadCommitted,
    /// REPEATABLE READ (snapshot isolation on PostgreSQL).
    RepeatableRead,
    /// Snapshot isolation by name (Turso `BEGIN CONCURRENT`, refdb).
    Snapshot,
    /// SERIALIZABLE.
    Serializable,
}

/// Micro-operation kinds, mirroring `anomaly_history::Mop` variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MopKind {
    /// Item read.
    R,
    /// Item read `FOR UPDATE`.
    RLock,
    /// Append.
    Ap,
    /// Move.
    Mv,
    /// Insert.
    Ins,
    /// Delete.
    Del,
    /// Predicate read.
    Pr,
    /// Predicate read `FOR UPDATE`.
    PrLock,
    /// Aggregate.
    Agg,
    /// Upsert.
    Ups,
}

impl MopKind {
    /// Kind of a micro-operation.
    pub fn of(m: &anomaly_history::Mop) -> MopKind {
        use anomaly_history::Mop;
        match m {
            Mop::R { lock: false, .. } => MopKind::R,
            Mop::R { lock: true, .. } => MopKind::RLock,
            Mop::Ap { .. } => MopKind::Ap,
            Mop::Mv { .. } => MopKind::Mv,
            Mop::Ins { .. } => MopKind::Ins,
            Mop::Del { .. } => MopKind::Del,
            Mop::Pr { lock: false, .. } => MopKind::Pr,
            Mop::Pr { lock: true, .. } => MopKind::PrLock,
            Mop::Agg { .. } => MopKind::Agg,
            Mop::Ups { .. } => MopKind::Ups,
        }
    }
}

/// Endpoint within a target that a session can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EndpointKind {
    /// Primary or only endpoint.
    Primary,
    /// Read replica.
    Replica,
    /// Connection pooler.
    Pooler,
}

/// What a target supports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Supported micro-operations.
    pub ops: Vec<MopKind>,
    /// Supported isolation levels.
    pub levels: Vec<Isolation>,
    /// Endpoints available.
    pub endpoints: Vec<EndpointKind>,
    /// Interactive transactions (false for D1 batches).
    pub interactive: bool,
    /// Hosted service (budgets and TLS enforced).
    pub hosted: bool,
}

impl Capabilities {
    /// Whether every micro-operation of `txn` is supported.
    pub fn supports_txn(&self, txn: &[anomaly_history::Mop]) -> Result<(), MopKind> {
        txn.iter()
            .map(MopKind::of)
            .find(|k| !self.ops.contains(k))
            .map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::{AggFn, Mop, Pred};

    #[test]
    #[allow(clippy::too_many_lines)] // one table of cases
    fn kinds_and_support() {
        let p = Pred {
            lo: None,
            hi: Some(2),
            grp: None,
        };
        let all = [
            (
                Mop::R {
                    tbl: 0,
                    id: 1,
                    lock: false,
                    out: None,
                },
                MopKind::R,
            ),
            (
                Mop::R {
                    tbl: 0,
                    id: 1,
                    lock: true,
                    out: None,
                },
                MopKind::RLock,
            ),
            (
                Mop::Ap {
                    tbl: 0,
                    id: 1,
                    tok: 1,
                },
                MopKind::Ap,
            ),
            (
                Mop::Mv {
                    tbl: 0,
                    id: 1,
                    tok: 1,
                    attr: 1,
                },
                MopKind::Mv,
            ),
            (
                Mop::Ins {
                    tbl: 0,
                    id: 1,
                    tok: 1,
                    attr: 1,
                    wbit: 0,
                    grp: 0,
                },
                MopKind::Ins,
            ),
            (
                Mop::Del {
                    tbl: 0,
                    id: 1,
                    tok: 1,
                },
                MopKind::Del,
            ),
            (
                Mop::Pr {
                    tbl: 0,
                    pred: p,
                    lock: false,
                    out: None,
                },
                MopKind::Pr,
            ),
            (
                Mop::Pr {
                    tbl: 0,
                    pred: p,
                    lock: true,
                    out: None,
                },
                MopKind::PrLock,
            ),
            (
                Mop::Agg {
                    tbl: 0,
                    pred: p,
                    func: AggFn::Count,
                    out: None,
                },
                MopKind::Agg,
            ),
            (
                Mop::Ups {
                    tbl: 0,
                    id: 1,
                    tok: 1,
                    attr: 0,
                    wbit: 0,
                    grp: 0,
                    out: None,
                },
                MopKind::Ups,
            ),
        ];
        for (m, k) in &all {
            assert_eq!(MopKind::of(m), *k);
        }
        let caps = Capabilities {
            ops: vec![MopKind::R, MopKind::Ap],
            levels: vec![Isolation::Serializable],
            endpoints: vec![EndpointKind::Primary],
            interactive: true,
            hosted: false,
        };
        assert_eq!(
            caps.supports_txn(&[all[0].0.clone(), all[2].0.clone()]),
            Ok(())
        );
        assert_eq!(caps.supports_txn(&[all[5].0.clone()]), Err(MopKind::Del));
    }
}
