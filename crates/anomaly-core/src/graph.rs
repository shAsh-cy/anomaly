//! Compressed sparse row adjacency over transaction indices.

use crate::edges::{Edge, Label};

/// Outgoing edges per node; `edges` holds indices into the edge list.
#[derive(Debug, Default)]
pub(crate) struct Graph {
    pub(crate) n: usize,
    offsets: Vec<u32>,
    to: Vec<u32>,
    from: Vec<u32>,
    labels: Vec<Label>,
    /// Index of each adjacency entry in the edge list.
    pub(crate) edge: Vec<u32>,
}

impl Graph {
    /// Build from edges sorted by `from`.
    pub(crate) fn build(n: usize, list: &[Edge]) -> Graph {
        let mut offsets = vec![0u32; n + 1];
        for e in list {
            if let Some(o) = offsets.get_mut(e.from as usize + 1) {
                *o += 1;
            }
        }
        for i in 0..n {
            offsets[i + 1] += offsets[i];
        }
        let mut g = Graph {
            n,
            offsets,
            to: Vec::with_capacity(list.len()),
            from: Vec::with_capacity(list.len()),
            labels: Vec::with_capacity(list.len()),
            edge: Vec::with_capacity(list.len()),
        };
        for (i, e) in list.iter().enumerate() {
            g.to.push(e.to);
            g.from.push(e.from);
            g.labels.push(e.label);
            g.edge.push(u32::try_from(i).unwrap_or(u32::MAX));
        }
        g
    }

    /// Adjacency positions of `v`.
    pub(crate) fn range(&self, v: u32) -> std::ops::Range<usize> {
        let v = v as usize;
        let a = self.offsets.get(v).copied().unwrap_or(0) as usize;
        let b = self.offsets.get(v + 1).copied().unwrap_or(0) as usize;
        a..b
    }

    pub(crate) fn target(&self, pos: usize) -> u32 {
        self.to[pos]
    }

    pub(crate) fn source(&self, pos: usize) -> u32 {
        self.from[pos]
    }

    pub(crate) fn label(&self, pos: usize) -> Label {
        self.labels[pos]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::EdgeSource;

    #[test]
    fn csr() {
        let e = |from, to| Edge {
            from,
            to,
            label: Label::Ww,
            source: EdgeSource::Item,
            why: 0,
        };
        let g = Graph::build(3, &[e(0, 1), e(0, 2), e(2, 0)]);
        assert_eq!(g.range(0), 0..2);
        assert_eq!(g.range(1), 2..2);
        assert_eq!(g.target(2), 0);
        assert_eq!(g.label(0), Label::Ww);
        assert_eq!(g.range(9), 0..0);
    }
}
