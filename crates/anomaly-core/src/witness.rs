//! Witness search per class and order level.
//!
//! For each order level (data only, process, session, then all order
//! edges for real time; process and session are incomparable, ADR 0011)
//! and each class, the graph restricted to the labels the
//! class may use is split into strongly connected components, and each
//! component not already covered by a witness of the same class from a
//! weaker level is searched. Each reported anomaly is therefore the
//! weakest-order witness of its class in its region of the graph.

use crate::budget::Budget;
use crate::classify::classify;
use crate::edges::Label;
use crate::graph::Graph;
use crate::minimal::minimize;
use crate::scc::sccs;
use crate::search::{Scope, Searcher, Target};
use anomaly_history::{CycleBase, OrderTag};

/// A cycle witness: edge-list indices in cycle order, starting at the
/// smallest transaction index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Witness {
    pub(crate) edges: Vec<u32>,
    pub(crate) base: CycleBase,
    pub(crate) order: OrderTag,
}

/// Search outcome.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) witnesses: Vec<Witness>,
    /// Classes whose search the budget cut short.
    pub(crate) incomplete: Vec<(CycleBase, OrderTag)>,
}

const LEVELS: [OrderTag; 4] = [
    OrderTag::None,
    OrderTag::Process,
    OrderTag::Session,
    OrderTag::Realtime,
];

fn order_mask(tag: OrderTag) -> u8 {
    let (p, s, r) = (
        Label::Process.bit(),
        Label::Session.bit(),
        Label::Realtime.bit(),
    );
    match tag {
        OrderTag::None => 0,
        OrderTag::Process => p,
        OrderTag::Session => s,
        OrderTag::Realtime => p | s | r,
    }
}

/// Whether order level `a` is contained in level `b`.
fn weaker(a: OrderTag, b: OrderTag) -> bool {
    a == b || a == OrderTag::None || b == OrderTag::Realtime
}

/// Search every class at every order level.
/// `ok_nodes[v]`: transaction `v` committed with `ok`. Under read
/// uncommitted an observed `info` writer may have aborted, so `G0` counts
/// only cycles of `ok` transactions (SPEC 4.1, H8).
pub(crate) fn search(g: &Graph, ok_nodes: &[bool], budget: &mut Budget) -> Found {
    let mut found = Found::default();
    let mut searcher = Searcher::new(g.n);
    // Bit `t` of `covered[l][v]`: `v` lies on a reported witness of class
    // `t` found at level `l`.
    let mut covered = vec![vec![0u8; g.n]; LEVELS.len()];
    for (li, tag) in LEVELS.into_iter().enumerate() {
        for (ti, t) in Target::ALL.into_iter().enumerate() {
            if budget.exhausted() {
                found.incomplete.push((t.base(), tag));
                continue;
            }
            let bit = 1u8 << ti;
            let mask = t.data_mask() | order_mask(tag);
            let only = (t == Target::G0).then_some(ok_nodes);
            let sc = sccs(g, mask, only);
            for (ci, members) in sc.members.iter().enumerate() {
                let seen = |v: u32| {
                    (0..=li)
                        .filter(|&l| weaker(LEVELS[l], tag))
                        .any(|l| covered[l][v as usize] & bit != 0)
                };
                if members.iter().any(|&v| seen(v)) {
                    continue;
                }
                let scope = Scope {
                    of: &sc.comp,
                    id: u32::try_from(ci).unwrap_or(u32::MAX),
                };
                if let Some(c) = searcher.find(g, members, scope, mask, t, budget) {
                    let c = minimize(g, &mut searcher, c, t, mask, budget);
                    if let Some(w) = witness(g, &c, t) {
                        for &p in &c {
                            covered[li][g.source(p) as usize] |= bit;
                        }
                        found.witnesses.push(w);
                    }
                }
                if budget.exhausted() {
                    found.incomplete.push((t.base(), tag));
                    break;
                }
            }
        }
    }
    found
}

fn witness(g: &Graph, c: &[usize], t: Target) -> Option<Witness> {
    let labels: Vec<Label> = c.iter().map(|&p| g.label(p)).collect();
    let (base, order) = classify(&labels)?;
    if base != t.base() {
        return None;
    }
    let start = (0..c.len()).min_by_key(|&i| g.source(c[i]))?;
    let edges = c[start..]
        .iter()
        .chain(&c[..start])
        .map(|&p| g.edge[p])
        .collect();
    Some(Witness { edges, base, order })
}
