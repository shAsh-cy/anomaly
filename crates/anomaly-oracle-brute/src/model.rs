//! Consistency models, encoded from their published definitions (see
//! `docs/theory/MODELS.md`). This table is deliberately independent of
//! `anomaly-core`'s: same names, separate encoding.
//!
//! Every model's graph condition is "some relation over the DSG is
//! acyclic", checked by plain depth-first search:
//!
//! | Model | Non-cycle conditions | Acyclic relation |
//! | --- | --- | --- |
//! | read-uncommitted | none | `ww` (G0) |
//! | read-committed | no G1a, G1b | `ww + wr` (G0, G1c) |
//! | repeatable-read | no G1a, G1b | `ww + wr + item rw` (G1c, G2-item) |
//! | snapshot-isolation | no G1a, G1b; snapshot reads | `D ; rw?` with `D = ww + wr` |
//! | serializable | no G1a, G1b; snapshot reads | `ww + wr + rw` |
//! | strong-session-snapshot-isolation | as SI | `D ; rw?`, `D = ww + wr + process + session` |
//! | strong-session-serializable | as serializable | `ww + wr + rw + process + session` |
//! | strict-serializable | as serializable | `ww + wr + rw + process + session + realtime` |
//!
//! `D ; rw?` is Cerone and Gotsman's characterisation of snapshot isolation:
//! the relation "a D edge, optionally followed by one anti-dependency" is
//! acyclic exactly when no cycle has its anti-dependencies pairwise
//! non-adjacent (G-single, G-nonadjacent). Anti-dependencies of both tags
//! count. "Snapshot reads" is the rule that two predicate reads of the same
//! predicate in one transaction, with no write of that transaction to the
//! table between them, chose the same version set.

use crate::dsg::{Edge, Ek};

/// A consistency model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Model {
    /// Adya PL-1.
    ReadUncommitted,
    /// Adya PL-2.
    ReadCommitted,
    /// Adya PL-2.99.
    RepeatableRead,
    /// Snapshot isolation.
    SnapshotIsolation,
    /// Adya PL-3.
    Serializable,
    /// Snapshot isolation plus process and session order.
    StrongSessionSnapshotIsolation,
    /// Serializable plus process and session order.
    StrongSessionSerializable,
    /// Serializable plus process, session and real-time order.
    StrictSerializable,
}

impl Model {
    /// Every model, weakest first.
    pub const ALL: [Model; 8] = [
        Model::ReadUncommitted,
        Model::ReadCommitted,
        Model::RepeatableRead,
        Model::SnapshotIsolation,
        Model::Serializable,
        Model::StrongSessionSnapshotIsolation,
        Model::StrongSessionSerializable,
        Model::StrictSerializable,
    ];

    /// Name used on the command line and in reports.
    pub fn name(self) -> &'static str {
        match self {
            Model::ReadUncommitted => "read-uncommitted",
            Model::ReadCommitted => "read-committed",
            Model::RepeatableRead => "repeatable-read",
            Model::SnapshotIsolation => "snapshot-isolation",
            Model::Serializable => "serializable",
            Model::StrongSessionSnapshotIsolation => "strong-session-snapshot-isolation",
            Model::StrongSessionSerializable => "strong-session-serializable",
            Model::StrictSerializable => "strict-serializable",
        }
    }

    /// Look a model up by name.
    pub fn parse(name: &str) -> Option<Model> {
        Model::ALL.into_iter().find(|m| m.name() == name)
    }

    /// Whether aborted and intermediate reads (G1a, G1b) are allowed. Only
    /// read-uncommitted allows them.
    pub(crate) fn dirty_ok(self) -> bool {
        self == Model::ReadUncommitted
    }

    /// Whether repeated predicate reads must see the same version set.
    pub(crate) fn snapshot_reads(self) -> bool {
        !matches!(
            self,
            Model::ReadUncommitted | Model::ReadCommitted | Model::RepeatableRead
        )
    }

    /// Whether the DSG of a completion satisfies the model's cycle rules.
    pub(crate) fn graph_ok(self, n: usize, edges: &[Edge]) -> bool {
        let pick = |f: &dyn Fn(Ek) -> bool| -> Vec<(usize, usize)> {
            edges
                .iter()
                .filter(|e| f(e.kind))
                .map(|e| (e.from, e.to))
                .collect()
        };
        let dep = |k: Ek| matches!(k, Ek::Ww | Ek::WrItem | Ek::WrPred);
        let anti = |k: Ek| matches!(k, Ek::RwItem | Ek::RwPred);
        // ADR 0011: the strong-session models enforce session order only;
        // strict serializable keeps process order (real time contains it).
        let session = |k: Ek| k == Ek::Session;
        match self {
            Model::ReadUncommitted => !has_cycle(n, &pick(&|k| k == Ek::Ww)),
            Model::ReadCommitted => !has_cycle(n, &pick(&dep)),
            Model::RepeatableRead => !has_cycle(n, &pick(&|k| dep(k) || k == Ek::RwItem)),
            Model::SnapshotIsolation => !si_cycle(n, &pick(&dep), &pick(&anti)),
            Model::Serializable => !has_cycle(n, &pick(&|k| dep(k) || anti(k))),
            Model::StrongSessionSnapshotIsolation => {
                !si_cycle(n, &pick(&|k| dep(k) || session(k)), &pick(&anti))
            }
            Model::StrongSessionSerializable => {
                !has_cycle(n, &pick(&|k| dep(k) || anti(k) || session(k)))
            }
            Model::StrictSerializable => !has_cycle(n, &pick(&|_| true)),
        }
    }
}

/// Whether the directed graph on nodes `0..n` has a cycle (a self-loop
/// counts). Iterative depth-first search with three colours.
pub(crate) fn has_cycle(n: usize, edges: &[(usize, usize)]) -> bool {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b) in edges {
        if a >= n || b >= n {
            continue;
        }
        if a == b {
            return true;
        }
        adj[a].push(b);
    }
    // 0 = unvisited, 1 = on the current path, 2 = finished.
    let mut colour = vec![0u8; n];
    for root in 0..n {
        if colour[root] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        colour[root] = 1;
        while let Some(top) = stack.last_mut() {
            let node = top.0;
            if let Some(&succ) = adj[node].get(top.1) {
                top.1 += 1;
                match colour[succ] {
                    1 => return true,
                    0 => {
                        colour[succ] = 1;
                        stack.push((succ, 0));
                    }
                    _ => {}
                }
            } else {
                colour[node] = 2;
                stack.pop();
            }
        }
    }
    false
}

/// Whether `D ; rw?` has a cycle: the relation holding between a and c when
/// `a -D-> c`, or `a -D-> b -rw-> c` for some b.
pub(crate) fn si_cycle(n: usize, d: &[(usize, usize)], rw: &[(usize, usize)]) -> bool {
    let mut r: Vec<(usize, usize)> = d.to_vec();
    for &(a, b) in d {
        for &(b2, c) in rw {
            if b == b2 {
                r.push((a, c));
            }
        }
    }
    has_cycle(n, &r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for m in Model::ALL {
            assert_eq!(Model::parse(m.name()), Some(m));
        }
        assert_eq!(Model::parse("nope"), None);
    }

    #[test]
    fn cycles() {
        assert!(!has_cycle(3, &[(0, 1), (1, 2)]));
        assert!(has_cycle(3, &[(0, 1), (1, 2), (2, 0)]));
        assert!(has_cycle(1, &[(0, 0)]));
        assert!(!has_cycle(2, &[(0, 5)]));
        assert!(!has_cycle(4, &[(0, 1), (0, 2), (1, 3), (2, 3)]));
    }

    #[test]
    fn si_relation() {
        // Write skew: 0 -rw-> 1 -rw-> 0 has adjacent anti-dependencies.
        assert!(!si_cycle(2, &[], &[(0, 1), (1, 0)]));
        // Lost update: 0 -ww-> 1 -rw-> 0 has one anti-dependency.
        assert!(si_cycle(2, &[(0, 1)], &[(1, 0)]));
        // Long fork: 0 -wr-> 2 -rw-> 1 -wr-> 3 -rw-> 0, non-adjacent.
        assert!(si_cycle(4, &[(0, 2), (1, 3)], &[(2, 1), (3, 0)]));
    }
}
