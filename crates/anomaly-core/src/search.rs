//! Class-constrained cycle search: a breadth-first search over
//! (node, state) pairs, where the state is a small automaton over edge
//! labels, as in Elle. The search starts from one edge of the class's
//! required kind and returns the shortest closed walk through it that the
//! automaton accepts; walks that repeat a node are split into simple
//! cycles, keeping one of the target class.

use crate::budget::Budget;
use crate::classify::classify;
use crate::edges::{DATA, Label};
use crate::graph::Graph;
use crate::store::NONE;
use anomaly_history::CycleBase;
use std::collections::VecDeque;

/// A cycle class to search for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    G0,
    G1c,
    GSingle,
    GSinglePred,
    GNonadj,
    GNonadjPred,
    G2Item,
    G2,
}

const PREV_RW: u8 = 1;
const FLAG: u8 = 2;
const PRED: u8 = 4;
const STATES: usize = 8;

impl Target {
    pub(crate) const ALL: [Target; 8] = [
        Target::G0,
        Target::G1c,
        Target::GSingle,
        Target::GSinglePred,
        Target::GNonadj,
        Target::GNonadjPred,
        Target::G2Item,
        Target::G2,
    ];

    pub(crate) fn base(self) -> CycleBase {
        match self {
            Target::G0 => CycleBase::G0,
            Target::G1c => CycleBase::G1c,
            Target::GSingle => CycleBase::GSingle,
            Target::GSinglePred => CycleBase::GSinglePredicate,
            Target::GNonadj => CycleBase::GNonadjacent,
            Target::GNonadjPred => CycleBase::GNonadjacentPredicate,
            Target::G2Item => CycleBase::G2Item,
            Target::G2 => CycleBase::G2,
        }
    }

    /// Data labels a cycle of this class may use.
    pub(crate) fn data_mask(self) -> u8 {
        let (ww, wr, ri, rp) = (
            Label::Ww.bit(),
            Label::Wr.bit(),
            Label::RwItem.bit(),
            Label::RwPred.bit(),
        );
        match self {
            Target::G0 => ww,
            Target::G1c => ww | wr,
            Target::GSingle | Target::GNonadj | Target::G2Item => ww | wr | ri,
            Target::GSinglePred => ww | wr | rp,
            Target::GNonadjPred | Target::G2 => DATA,
        }
    }

    pub(crate) fn starts(self, l: Label) -> bool {
        match self {
            Target::G0 => l == Label::Ww,
            Target::G1c => l == Label::Wr,
            Target::GSingle | Target::GNonadj | Target::G2Item => l == Label::RwItem,
            Target::GSinglePred => l == Label::RwPred,
            Target::GNonadjPred | Target::G2 => l.is_rw(),
        }
    }

    fn init(l: Label) -> u8 {
        let mut s = 0;
        if l.is_rw() {
            s |= PREV_RW;
        }
        if l == Label::RwPred {
            s |= PRED;
        }
        s
    }

    fn step(self, st: u8, l: Label) -> Option<u8> {
        if !l.is_rw() {
            return Some(st & !PREV_RW);
        }
        let pred = if l == Label::RwPred { PRED } else { 0 };
        match self {
            Target::G0 | Target::G1c | Target::GSingle | Target::GSinglePred => None,
            Target::GNonadj | Target::GNonadjPred => {
                (st & PREV_RW == 0).then_some(PREV_RW | FLAG | (st & PRED) | pred)
            }
            Target::G2Item | Target::G2 => {
                let adj = if st & PREV_RW != 0 { FLAG } else { 0 };
                Some(PREV_RW | (st & (FLAG | PRED)) | adj | pred)
            }
        }
    }

    fn accept(self, st: u8) -> bool {
        let adjacent = st & (FLAG | PREV_RW) != 0;
        match self {
            Target::G0 | Target::G1c | Target::GSingle | Target::GSinglePred => true,
            Target::GNonadj => st & PREV_RW == 0 && st & FLAG != 0,
            Target::GNonadjPred => st & PREV_RW == 0 && st & FLAG != 0 && st & PRED != 0,
            Target::G2Item => adjacent,
            Target::G2 => adjacent && st & PRED != 0,
        }
    }
}

/// Which nodes a search may visit: `scope[v] == id`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scope<'a> {
    pub(crate) of: &'a [u32],
    pub(crate) id: u32,
}

impl Scope<'_> {
    pub(crate) fn has_node(&self, v: u32) -> bool {
        self.of.get(v as usize) == Some(&self.id)
    }
}

/// Reusable search buffers.
#[derive(Debug, Default)]
pub(crate) struct Searcher {
    seen: Vec<u32>,
    stamp: u32,
    parent: Vec<u32>,
    pstate: Vec<u8>,
    queue: VecDeque<(u32, u8)>,
}

impl Searcher {
    pub(crate) fn new(n: usize) -> Searcher {
        Searcher {
            seen: vec![0; n * STATES],
            stamp: 0,
            parent: vec![NONE; n * STATES],
            pstate: vec![0; n * STATES],
            queue: VecDeque::new(),
        }
    }

    fn next_stamp(&mut self) -> u32 {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.seen.iter_mut().for_each(|x| *x = 0);
            self.stamp = 1;
        }
        self.stamp
    }

    /// Find a simple cycle of class `t` within `scope`, trying start edges
    /// in node order. Returns adjacency positions in cycle order.
    pub(crate) fn find(
        &mut self,
        g: &Graph,
        nodes: &[u32],
        scope: Scope<'_>,
        mask: u8,
        t: Target,
        budget: &mut Budget,
    ) -> Option<Vec<usize>> {
        for &a in nodes {
            for p in g.range(a) {
                let l = g.label(p);
                if l.bit() & mask == 0 || !t.starts(l) || !scope.has_node(g.target(p)) {
                    continue;
                }
                if let Some(walk) = self.bfs(g, scope, mask, t, (a, p), budget)
                    && let Some(c) = simple_of_class(g, walk, t)
                {
                    return Some(c);
                }
                if budget.exhausted() {
                    return None;
                }
            }
        }
        None
    }

    /// Shortest accepted closed walk through the start edge `(a, p)`.
    pub(crate) fn bfs(
        &mut self,
        g: &Graph,
        scope: Scope<'_>,
        mask: u8,
        target: Target,
        start: (u32, usize),
        budget: &mut Budget,
    ) -> Option<Vec<usize>> {
        let (origin, p0) = start;
        let stamp = self.next_stamp();
        self.queue.clear();
        let first = g.target(p0);
        let s0 = Target::init(g.label(p0));
        let i0 = first as usize * STATES + usize::from(s0);
        self.seen[i0] = stamp;
        self.parent[i0] = NONE;
        self.queue.push_back((first, s0));
        while let Some((v, st)) = self.queue.pop_front() {
            if !budget.spend(1) {
                return None;
            }
            for p in g.range(v) {
                let l = g.label(p);
                if l.bit() & mask == 0 {
                    continue;
                }
                let next = g.target(p);
                if !scope.has_node(next) {
                    continue;
                }
                let Some(ns) = target.step(st, l) else {
                    continue;
                };
                if next == origin && target.accept(ns) {
                    let mut path = self.unwind(g, v, st);
                    path.insert(0, p0);
                    path.push(p);
                    return Some(path);
                }
                let i = next as usize * STATES + usize::from(ns);
                if self.seen[i] != stamp {
                    self.seen[i] = stamp;
                    self.parent[i] = u32::try_from(p).unwrap_or(NONE);
                    self.pstate[i] = st;
                    self.queue.push_back((next, ns));
                }
            }
        }
        None
    }

    /// Adjacency positions from the start node's successor to `(v, st)`.
    fn unwind(&self, g: &Graph, v: u32, st: u8) -> Vec<usize> {
        let mut out = Vec::new();
        let (mut v, mut st) = (v, st);
        loop {
            let i = v as usize * STATES + usize::from(st);
            let p = self.parent[i];
            if p == NONE {
                break;
            }
            out.push(p as usize);
            v = g.source(p as usize);
            st = self.pstate[i];
        }
        out.reverse();
        out
    }
}

/// Reduce a closed walk to a simple cycle of class `t`, if one of its
/// parts has that class.
pub(crate) fn simple_of_class(g: &Graph, walk: Vec<usize>, t: Target) -> Option<Vec<usize>> {
    let mut stack = vec![walk];
    while let Some(w) = stack.pop() {
        let nodes: Vec<u32> = w.iter().map(|&p| g.source(p)).collect();
        let repeat = (0..nodes.len()).find_map(|i| {
            (i + 1..nodes.len())
                .find(|&j| nodes[j] == nodes[i])
                .map(|j| (i, j))
        });
        match repeat {
            None => {
                let labels: Vec<Label> = w.iter().map(|&p| g.label(p)).collect();
                if classify(&labels).is_some_and(|(b, _)| b == t.base()) {
                    return Some(w);
                }
            }
            Some((i, j)) => {
                let inner = w[i..j].to_vec();
                let mut outer = w[j..].to_vec();
                outer.extend_from_slice(&w[..i]);
                stack.push(outer);
                stack.push(inner);
            }
        }
    }
    None
}
