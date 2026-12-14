//! Strongly connected components by an iterative Tarjan's algorithm.

use crate::graph::Graph;
use crate::store::NONE;

/// Component labelling: `comp[v]` is the component of `v`, or `NONE` when
/// `v` is alone in its component; `count` components have two or more
/// nodes, numbered from 0 in order of their smallest node.
#[derive(Debug, Default)]
pub(crate) struct Sccs {
    pub(crate) comp: Vec<u32>,
    pub(crate) members: Vec<Vec<u32>>,
}

/// Components of the subgraph whose edge labels are in `mask`, over the
/// nodes `allowed` admits (every node when `None`).
pub(crate) fn sccs(g: &Graph, mask: u8, allowed: Option<&[bool]>) -> Sccs {
    let ok = |v: usize| allowed.is_none_or(|a| a.get(v).copied().unwrap_or(false));
    let n = g.n;
    let mut index = vec![NONE; n];
    let mut low = vec![0u32; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<u32> = Vec::new();
    // (node, next adjacency position)
    let mut call: Vec<(u32, usize)> = Vec::new();
    let mut next = 0u32;
    let mut raw: Vec<Vec<u32>> = Vec::new();
    for root in 0..n {
        if index[root] != NONE || !ok(root) {
            continue;
        }
        let root = u32::try_from(root).unwrap_or(NONE);
        call.push((root, g.range(root).start));
        index[root as usize] = next;
        low[root as usize] = next;
        next += 1;
        stack.push(root);
        on_stack[root as usize] = true;
        while let Some(&(v, start)) = call.last() {
            let end = g.range(v).end;
            let mut pos = start;
            let mut child = None;
            while pos < end {
                let p = pos;
                pos += 1;
                let w = g.target(p);
                let wu = w as usize;
                if g.label(p).bit() & mask == 0 || !ok(wu) {
                    continue;
                }
                if index[wu] == NONE {
                    child = Some(w);
                    break;
                } else if on_stack[wu] {
                    low[v as usize] = low[v as usize].min(index[wu]);
                }
            }
            if let Some(top) = call.last_mut() {
                top.1 = pos;
            }
            if let Some(w) = child {
                let wu = w as usize;
                index[wu] = next;
                low[wu] = next;
                next += 1;
                stack.push(w);
                on_stack[wu] = true;
                call.push((w, g.range(w).start));
                continue;
            }
            call.pop();
            if let Some(&(parent, _)) = call.last() {
                low[parent as usize] = low[parent as usize].min(low[v as usize]);
            }
            if low[v as usize] == index[v as usize] {
                let mut comp = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack[w as usize] = false;
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                if comp.len() > 1 {
                    comp.sort_unstable();
                    raw.push(comp);
                }
            }
        }
    }
    raw.sort_unstable_by_key(|c| c[0]);
    let mut comp = vec![NONE; n];
    for (ci, members) in raw.iter().enumerate() {
        for &v in members {
            comp[v as usize] = u32::try_from(ci).unwrap_or(NONE);
        }
    }
    Sccs { comp, members: raw }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edges::{Edge, Label};
    use anomaly_history::EdgeSource;

    fn g(n: usize, es: &[(u32, u32, Label)]) -> Graph {
        let mut list: Vec<Edge> = es
            .iter()
            .map(|&(from, to, label)| Edge {
                from,
                to,
                label,
                source: EdgeSource::Item,
                why: 0,
            })
            .collect();
        list.sort_by_key(|e| e.from);
        Graph::build(n, &list)
    }

    #[test]
    fn finds_components() {
        let gr = g(
            6,
            &[
                (0, 1, Label::Ww),
                (1, 2, Label::Ww),
                (2, 0, Label::Ww),
                (2, 3, Label::Ww),
                (3, 4, Label::Wr),
                (4, 3, Label::RwItem),
            ],
        );
        let s = sccs(&gr, 0xff, None);
        assert_eq!(s.members, vec![vec![0, 1, 2], vec![3, 4]]);
        assert_eq!(s.comp[5], NONE);
        let s = sccs(&gr, Label::Ww.bit() | Label::Wr.bit(), None);
        assert_eq!(s.members, vec![vec![0, 1, 2]]);
        let only = [true, true, false, true, true, true];
        let s = sccs(&gr, 0xff, Some(&only));
        assert_eq!(s.members, vec![vec![3, 4]]);
        let s = sccs(&gr, Label::Ww.bit() | Label::Wr.bit(), None);
        assert_eq!(s.members, vec![vec![0, 1, 2]]);
    }

    #[test]
    fn long_path_is_iterative() {
        let n = 200_000u32;
        let es: Vec<(u32, u32, Label)> = (0..n).map(|i| (i, (i + 1) % n, Label::Ww)).collect();
        let s = sccs(&g(n as usize, &es), 0xff, None);
        assert_eq!(s.members.len(), 1);
        assert_eq!(s.members[0].len(), n as usize);
    }
}
