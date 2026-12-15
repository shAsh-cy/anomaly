//! Canonical skeletons: per transaction an outcome and a shape, plus a
//! layout, listed once per orbit under renaming of transactions and rows.
//!
//! Transaction kinds (outcome, shape) are numbered shortest first; a
//! skeleton is a non-decreasing tuple of kind numbers and a layout. It is
//! kept only if no permutation of the transactions combined with a
//! permutation of the row labels gives a lexicographically smaller
//! (kinds, layout key).

use super::SyntaxBounds;
use super::layout::{Layout, layouts};
use crate::enumerate::{Letter, OpKind};
use anomaly_history::OpType;
use std::collections::HashMap;

/// A transaction kind: outcome and letters (indices into the alphabet).
type Kind = (OpType, Vec<u16>);

/// Every canonical skeleton within the bounds.
#[derive(Debug, Clone)]
pub struct Skeletons {
    pub(crate) bounds: SyntaxBounds,
    pub(crate) alphabet: Vec<Letter>,
    kinds: Vec<Kind>,
    /// `len_end[l]`: kinds `0..len_end[l]` have at most `l` letters.
    len_end: Vec<usize>,
    /// Per row permutation, kind index to kind index.
    perms: Vec<Vec<usize>>,
    /// Layouts per outcome vector.
    layouts: HashMap<Vec<OpType>, Vec<Layout>>,
}

/// One skeleton: kinds and layout.
#[derive(Debug, Clone)]
pub(crate) struct Plan<'a> {
    pub txns: Vec<(OpType, Vec<Letter>)>,
    pub layout: &'a Layout,
}

fn alphabet(b: &SyntaxBounds) -> Vec<Letter> {
    let mut out = Vec::new();
    let l = |kind, row, attr, pred| Letter {
        kind,
        row,
        attr,
        pred,
    };
    for &k in &b.ops {
        match k {
            OpKind::R | OpKind::Ap | OpKind::Del => out.extend((1..=b.rows).map(|r| l(k, r, 0, 0))),
            OpKind::Mv | OpKind::Ins | OpKind::Ups => {
                for r in 1..=b.rows {
                    out.extend(b.attrs.iter().map(|&a| l(k, r, a, 0)));
                }
            }
            OpKind::Pr | OpKind::Count | OpKind::Sum => {
                out.extend((0..b.preds.len()).map(|p| l(k, 0, 0, p)));
            }
        }
    }
    out
}

pub(crate) fn is_read(k: OpKind) -> bool {
    matches!(k, OpKind::R | OpKind::Pr | OpKind::Count | OpKind::Sum)
}

/// Row permutations of `1..=rows` (identity first).
fn row_perms(rows: u64) -> Vec<Vec<u64>> {
    let mut out = vec![vec![]];
    for r in 1..=rows {
        let mut next = Vec::new();
        for p in &out {
            for at in 0..=p.len() {
                let mut q = p.clone();
                q.insert(at, r);
                next.push(q);
            }
        }
        out = next;
    }
    out.sort();
    out
}

impl Skeletons {
    /// Prepare the listing.
    pub fn new(bounds: SyntaxBounds) -> Skeletons {
        let alphabet = alphabet(&bounds);
        let mut kinds: Vec<Kind> = Vec::new();
        let mut len_end = vec![0];
        let mut layer: Vec<Vec<u16>> = vec![Vec::new()];
        let n = u16::try_from(alphabet.len()).unwrap_or(u16::MAX);
        for _ in 0..bounds.max_mops {
            layer = layer
                .iter()
                .flat_map(|s| {
                    (0..n).map(move |a| {
                        let mut t = s.clone();
                        t.push(a);
                        t
                    })
                })
                .collect();
            for &o in &bounds.outcomes {
                for s in &layer {
                    let inert = s.iter().any(|&a| is_read(alphabet[a as usize].kind));
                    if o == OpType::Ok || bounds.inert_reads || !inert {
                        kinds.push((o, s.clone()));
                    }
                }
            }
            len_end.push(kinds.len());
        }
        let index: HashMap<&Kind, usize> = kinds.iter().enumerate().map(|(i, k)| (k, i)).collect();
        let mut perms = Vec::new();
        for p in row_perms(bounds.rows) {
            let letter_map: Vec<u16> = alphabet
                .iter()
                .map(|x| {
                    let at = usize::try_from(x.row).unwrap_or(0);
                    let row = if at == 0 {
                        0
                    } else {
                        p.get(at - 1).copied().unwrap_or(0)
                    };
                    let y = Letter { row, ..*x };
                    let i = alphabet.iter().position(|z| *z == y).unwrap_or(0);
                    u16::try_from(i).unwrap_or(0)
                })
                .collect();
            let map = kinds
                .iter()
                .map(|(o, s)| {
                    let t: Kind = (*o, s.iter().map(|&a| letter_map[a as usize]).collect());
                    index.get(&t).copied().unwrap_or(usize::MAX)
                })
                .collect();
            perms.push(map);
        }
        let mut all: Vec<Vec<OpType>> = vec![Vec::new()];
        for _ in 0..bounds.txns {
            all = all
                .iter()
                .flat_map(|v| {
                    bounds.outcomes.iter().map(move |&o| {
                        let mut w = v.clone();
                        w.push(o);
                        w
                    })
                })
                .collect();
        }
        let layouts = all
            .into_iter()
            .map(|o| {
                let l = layouts(&o, bounds.orders);
                (o, l)
            })
            .collect();
        Skeletons {
            bounds,
            alphabet,
            kinds,
            len_end,
            perms,
            layouts,
        }
    }

    /// Transaction kinds (outcome, shape) within the bounds.
    pub fn kinds(&self) -> usize {
        self.kinds.len()
    }

    /// Call `f` with every canonical skeleton, in a fixed order.
    pub(crate) fn for_each(&self, f: &mut dyn FnMut(&Plan<'_>)) {
        let mut digits = Vec::with_capacity(self.bounds.txns);
        self.walk(&mut digits, 0, 0, f);
    }

    /// Non-decreasing kind tuples within the total bound whose `attr`
    /// values matter (without predicate letters only `attrs[0]` is used).
    fn walk(&self, d: &mut Vec<usize>, from: usize, used: usize, f: &mut dyn FnMut(&Plan<'_>)) {
        if d.len() == self.bounds.txns {
            if self.attrs_canonical(d) {
                self.emit(d, f);
            }
            return;
        }
        let left = self.bounds.max_total.saturating_sub(used);
        let end = self.len_end[left.min(self.bounds.max_mops)];
        for k in from..end {
            d.push(k);
            let len = self.kinds[k].1.len();
            self.walk(d, k, used + len, f);
            d.pop();
        }
    }

    fn emit(&self, d: &[usize], f: &mut dyn FnMut(&Plan<'_>)) {
        let outcomes: Vec<OpType> = d.iter().map(|&k| self.kinds[k].0).collect();
        let Some(lays) = self.layouts.get(&outcomes) else {
            return;
        };
        for lay in lays {
            if self.canonical(d, lay) {
                let txns = d
                    .iter()
                    .map(|&k| {
                        let (o, s) = &self.kinds[k];
                        (*o, s.iter().map(|&a| self.alphabet[a as usize]).collect())
                    })
                    .collect();
                f(&Plan { txns, layout: lay });
            }
        }
    }

    fn attrs_canonical(&self, d: &[usize]) -> bool {
        let letters = || {
            d.iter()
                .flat_map(|&k| &self.kinds[k].1)
                .map(|&a| &self.alphabet[a as usize])
        };
        let preds = letters().any(|l| matches!(l.kind, OpKind::Pr | OpKind::Count | OpKind::Sum));
        let first = self.bounds.attrs.first().copied().unwrap_or(0);
        preds || letters().all(|l| l.attr == first)
    }

    fn canonical(&self, d: &[usize], lay: &Layout) -> bool {
        let n = d.len();
        for sigma in perms(n) {
            for map in &self.perms {
                let mut d2 = vec![0usize; n];
                let mut k2 = vec![0u8; n * n];
                for i in 0..n {
                    d2[sigma[i]] = map[d[i]];
                    for j in 0..n {
                        k2[sigma[i] * n + sigma[j]] = lay.key[i * n + j];
                    }
                }
                if (d2.as_slice(), k2.as_slice()) < (d, lay.key.as_slice()) {
                    return false;
                }
            }
        }
        true
    }
}

/// Permutations of `0..n`.
fn perms(n: usize) -> Vec<Vec<usize>> {
    let mut out = vec![vec![]];
    for i in 0..n {
        let mut next = Vec::new();
        for p in &out {
            for at in 0..=p.len() {
                let mut q: Vec<usize> = p.clone();
                q.insert(at, i);
                next.push(q);
            }
        }
        out = next;
    }
    out
}
