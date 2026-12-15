//! Predicate satisfaction of row versions and the per-table sorted index
//! of `(attr, row)` that lets each predicate read touch only rows that can
//! match it (H2).

use crate::store::{NONE, Row, Store, WKind};
use anomaly_history::Pred;
use rustc_hash::FxHashMap;

/// Whether version `k` (0 is `absent`) of `r` satisfies `p`, if known.
pub(crate) fn sat(r: &Row, k: usize, p: &Pred) -> Option<bool> {
    if k == 0 {
        return Some(false);
    }
    let attr = (*r.attrs.get(k)?)?;
    sat_attr(r, attr, p)
}

fn sat_attr(r: &Row, attr: i64, p: &Pred) -> Option<bool> {
    if p.grp.is_some() {
        Some(p.sat(attr, r.grp?))
    } else {
        Some(p.sat(attr, 0))
    }
}

/// What the unobserved versions after the chain may look like.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Tail {
    /// Some unobserved version may satisfy the predicate.
    pub(crate) maybe_sat: bool,
    /// Some unobserved version (or the tombstone) may not satisfy it.
    pub(crate) maybe_unsat: bool,
}

/// Possible `attr` values of unobserved versions; `None` in the list means
/// unknown. Writes that keep `attr` inherit the last chain version's value.
pub(crate) fn tail_attrs(s: &Store, r: &Row) -> (Vec<Option<i64>>, bool) {
    let mut vals = Vec::new();
    let mut tomb = false;
    let mut inherit = false;
    for &w in &r.tail {
        let Some(w) = s.writes.get(w as usize) else {
            continue;
        };
        match w.kind {
            WKind::Del => tomb = true,
            WKind::Ins | WKind::Mv => vals.push(Some(w.attr)),
            WKind::Ups => {
                vals.push(Some(w.attr));
                inherit = true;
            }
            WKind::Ap => inherit = true,
        }
    }
    if inherit && !r.chain.is_empty() {
        vals.push(r.attrs.last().copied().flatten());
    }
    (vals, tomb)
}

/// Summarise the unobserved versions of `r` against `p`.
pub(crate) fn tail(s: &Store, r: &Row, p: &Pred) -> Tail {
    let (vals, tomb) = tail_attrs(s, r);
    let mut t = Tail {
        maybe_sat: false,
        maybe_unsat: tomb,
    };
    for v in vals {
        match v.and_then(|a| sat_attr(r, a, p)) {
            Some(true) => t.maybe_sat = true,
            Some(false) => t.maybe_unsat = true,
            None => {
                t.maybe_sat = true;
                t.maybe_unsat = true;
            }
        }
    }
    t
}

/// Whether some version of `r` may satisfy `p` (H2 relevance).
pub(crate) fn relevant(s: &Store, r: &Row, p: &Pred) -> bool {
    (1..=r.chain.len()).any(|k| sat(r, k, p) != Some(false)) || tail(s, r, p).maybe_sat
}

/// Per-table sorted `(attr, row)` pairs plus rows with an unknown `attr`.
#[derive(Debug, Default)]
pub(crate) struct Index {
    tables: FxHashMap<u16, TableIndex>,
    /// Per table, `(attr, row)` of the last observed version of every row
    /// that can take an H4 rw edge: not broken, never deleted, with a
    /// known last `attr`. Deleted rows never qualify, so predicate reads
    /// do not pay for the rows a long history has deleted.
    live: FxHashMap<u16, Vec<(i64, u32)>>,
    /// `last_unsat` answers per `(row, predicate)`.
    unsat: FxHashMap<(u32, Pred), Option<usize>>,
    stamp: Vec<u32>,
    query: u32,
}

#[derive(Debug, Default)]
struct TableIndex {
    sorted: Vec<(i64, u32)>,
    unknown: Vec<u32>,
}

impl Index {
    /// Index every row that is not broken.
    pub(crate) fn build(s: &Store) -> Index {
        let mut idx = Index {
            stamp: vec![0; s.rows.len()],
            ..Index::default()
        };
        for (ri, r) in s.rows.iter().enumerate() {
            if r.broken {
                continue;
            }
            let ri = u32::try_from(ri).unwrap_or(NONE);
            if r.dels == 0
                && let Some(Some(a)) = r.attrs.get(r.chain.len()).filter(|_| !r.chain.is_empty())
            {
                idx.live.entry(r.tbl).or_default().push((*a, ri));
            }
            let t = idx.tables.entry(r.tbl).or_default();
            let (tv, _) = tail_attrs(s, r);
            let mut unknown = false;
            for a in r.attrs.iter().skip(1).copied().chain(tv) {
                match a {
                    Some(a) => t.sorted.push((a, ri)),
                    None => unknown = true,
                }
            }
            if unknown {
                t.unknown.push(ri);
            }
        }
        for t in idx.tables.values_mut() {
            t.sorted.sort_unstable();
            t.sorted.dedup();
        }
        for t in idx.live.values_mut() {
            t.sort_unstable();
        }
        idx
    }

    /// The last chain position `k` (0 is `absent`) whose version does not
    /// certainly satisfy `p`. Cached: a long-lived row has a long chain,
    /// and every predicate read of the same predicate asks the same.
    pub(crate) fn last_unsat(&mut self, r: &Row, row: u32, p: &Pred) -> Option<usize> {
        *self.unsat.entry((row, *p)).or_insert_with(|| {
            (0..=r.chain.len())
                .rev()
                .find(|&k| sat(r, k, p) != Some(true))
        })
    }

    /// Rows of `tbl` that may take an H4 rw edge for `p`: never deleted,
    /// with a last observed version whose `attr` lies in `p`'s range,
    /// ascending. A superset of the rows `predicate::unmatched` accepts.
    pub(crate) fn h4_rows(&self, tbl: u16, p: &Pred) -> Vec<u32> {
        let Some(t) = self.live.get(&tbl) else {
            return Vec::new();
        };
        let lo = p.lo.unwrap_or(i64::MIN);
        let hi = p.hi.unwrap_or(i64::MAX);
        if lo > hi {
            return Vec::new();
        }
        let start = t.partition_point(|&(a, _)| a < lo);
        let mut out: Vec<u32> = t[start..]
            .iter()
            .take_while(|&&(a, _)| a <= hi)
            .map(|&(_, r)| r)
            .collect();
        out.sort_unstable();
        out
    }

    /// Rows of `tbl` with some version whose `attr` may lie in `p`'s
    /// range, ascending.
    pub(crate) fn rows(&mut self, tbl: u16, p: &Pred) -> Vec<u32> {
        let Some(t) = self.tables.get(&tbl) else {
            return Vec::new();
        };
        self.query = self.query.wrapping_add(1);
        if self.query == 0 {
            self.stamp.iter_mut().for_each(|x| *x = 0);
            self.query = 1;
        }
        let lo = p.lo.unwrap_or(i64::MIN);
        let hi = p.hi.unwrap_or(i64::MAX);
        let mut out = Vec::new();
        if lo <= hi {
            let start = t.sorted.partition_point(|&(a, _)| a < lo);
            for &(a, r) in &t.sorted[start..] {
                if a > hi {
                    break;
                }
                out.push(r);
            }
        }
        out.extend_from_slice(&t.unknown);
        let q = self.query;
        out.retain(|&r| match self.stamp.get_mut(r as usize) {
            Some(st) if *st != q => {
                *st = q;
                true
            }
            _ => false,
        });
        out.sort_unstable();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sat_and_index() {
        let mut store = Store::default();
        let ra = store.intern(0, 1);
        let rb = store.intern(0, 2);
        store.rows[ra as usize].chain = vec![10, 11];
        store.rows[ra as usize].attrs = vec![None, Some(0), Some(5)];
        store.rows[rb as usize].chain = vec![20];
        store.rows[rb as usize].attrs = vec![None, None];
        let pred = Pred {
            lo: Some(3),
            hi: None,
            grp: None,
        };
        let info = &store.rows[ra as usize];
        assert_eq!(sat(info, 0, &pred), Some(false));
        assert_eq!(sat(info, 1, &pred), Some(false));
        assert_eq!(sat(info, 2, &pred), Some(true));
        let gp = Pred {
            grp: Some(1),
            ..pred
        };
        assert_eq!(sat(info, 2, &gp), None);
        assert!(relevant(&store, info, &pred));
        assert_eq!(tail(&store, info, &pred), Tail::default());
        let mut idx = Index::build(&store);
        assert_eq!(idx.rows(0, &pred), vec![ra, rb]);
        let low = Pred {
            lo: None,
            hi: Some(-1),
            grp: None,
        };
        assert_eq!(idx.rows(0, &low), vec![rb]);
        assert_eq!(idx.rows(9, &low), Vec::<u32>::new());
    }
}
