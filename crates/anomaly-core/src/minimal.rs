//! Witness minimality: replace a witness by the shortest cycle of the same
//! class on a subset of its nodes, so no proper sub-cycle has that class.

use crate::budget::Budget;
use crate::classify::classify;
use crate::edges::Label;
use crate::graph::Graph;
use crate::search::{Scope, Searcher, Target, simple_of_class};

/// Largest witness checked by exhaustive enumeration.
const EXACT_NODES: usize = 12;
/// Enumeration steps before falling back to the breadth-first refinement.
const EXACT_STEPS: u64 = 200_000;

/// Shrink `cycle` (adjacency positions) to a minimal witness of class `t`
/// using only labels in `mask`.
pub(crate) fn minimize(
    g: &Graph,
    s: &mut Searcher,
    cycle: Vec<usize>,
    t: Target,
    mask: u8,
    budget: &mut Budget,
) -> Vec<usize> {
    let mut nodes: Vec<u32> = cycle.iter().map(|&p| g.source(p)).collect();
    nodes.sort_unstable();
    if nodes.len() <= EXACT_NODES
        && let Some(best) = exact(g, &nodes, t, mask, budget)
    {
        return if best.len() < cycle.len() {
            best
        } else {
            cycle
        };
    }
    refine(g, s, cycle, t, mask, budget)
}

/// Shortest simple cycle of class `t` on `nodes`, by enumeration. `None`
/// when the step cap is reached.
fn exact(
    g: &Graph,
    nodes: &[u32],
    target: Target,
    mask: u8,
    budget: &mut Budget,
) -> Option<Vec<usize>> {
    let size = nodes.len();
    let local = |v: u32| nodes.binary_search(&v).ok();
    let adj: Vec<Vec<(usize, usize)>> = nodes
        .iter()
        .map(|&u| {
            g.range(u)
                .filter(|&pos| g.label(pos).bit() & mask != 0)
                .filter_map(|pos| local(g.target(pos)).map(|j| (j, pos)))
                .collect()
        })
        .collect();
    let mut best: Option<Vec<usize>> = None;
    let mut steps = 0u64;
    let mut labels: Vec<Label> = Vec::with_capacity(size);
    for s in 0..size {
        // Stack of (local node, next adjacency index); path holds positions.
        let mut stack: Vec<(usize, usize)> = vec![(s, 0)];
        let mut path: Vec<usize> = Vec::new();
        let mut on = vec![false; size];
        on[s] = true;
        while let Some(&(v, i)) = stack.last() {
            steps += 1;
            if steps > EXACT_STEPS || !budget.spend(1) {
                return None;
            }
            let Some(&(next, pos)) = adj[v].get(i) else {
                stack.pop();
                on[v] = false;
                path.pop();
                continue;
            };
            if let Some(top) = stack.last_mut() {
                top.1 += 1;
            }
            let limit = best.as_ref().map_or(usize::MAX, Vec::len);
            if path.len() + 1 >= limit {
                continue;
            }
            if next == s {
                labels.clear();
                labels.extend(path.iter().chain([&pos]).map(|&q| g.label(q)));
                if classify(&labels).is_some_and(|(b, _)| b == target.base()) {
                    let mut cyc = path.clone();
                    cyc.push(pos);
                    best = Some(cyc);
                }
            } else if next > s && !on[next] {
                on[next] = true;
                path.push(pos);
                stack.push((next, 0));
            }
        }
    }
    best
}

/// Repeated breadth-first search restricted to the witness's nodes, for
/// witnesses too large to enumerate.
fn refine(
    g: &Graph,
    s: &mut Searcher,
    mut cycle: Vec<usize>,
    t: Target,
    mask: u8,
    budget: &mut Budget,
) -> Vec<usize> {
    let mut scope = vec![0u32; g.n];
    loop {
        let nodes: Vec<u32> = cycle.iter().map(|&p| g.source(p)).collect();
        for &v in &nodes {
            scope[v as usize] = 1;
        }
        let sc = Scope { of: &scope, id: 1 };
        let mut better = None;
        'outer: for &a in &nodes {
            for p in g.range(a) {
                let l = g.label(p);
                if !sc.has_node(g.target(p)) || l.bit() & mask == 0 || !t.starts(l) {
                    continue;
                }
                if let Some(w) = s.bfs(g, sc, mask, t, (a, p), budget)
                    && let Some(c) = simple_of_class(g, w, t)
                    && c.len() < cycle.len()
                {
                    better = Some(c);
                    break 'outer;
                }
                if budget.exhausted() {
                    break 'outer;
                }
            }
        }
        for &v in &nodes {
            scope[v as usize] = 0;
        }
        match better {
            Some(c) => cycle = c,
            None => return cycle,
        }
    }
}
