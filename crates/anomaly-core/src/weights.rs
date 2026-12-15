//! Per-group aggregate weights (ADR 0013, SPEC 4.3).
//!
//! Every row is created (by `ins` or an inserting `ups`) with a `grp` and
//! a weight `w = 2^wbit`, distinct within one `(table, grp)`. A `SUM(w)`
//! over a predicate with `grp = g` is then a `u64` bit set naming the
//! matched rows of group g. The weights come from every create write in
//! the history, whatever its transaction's outcome, so a row that only a
//! failed or indeterminate transaction created still owns its bit.
//!
//! A group is clean when each of its rows has one weight, every weight is
//! at most `MAX_WBIT`, and no two rows share one. In any other group a
//! sum may carry between equal weights, or a row's weight depends on
//! which of its creates landed, so the group's sums are not decoded.

use crate::store::{Store, WKind};
use anomaly_history::MAX_WBIT;
use rustc_hash::{FxHashMap, FxHashSet};

/// The rows of one `(table, grp)` by weight exponent.
#[derive(Debug, Default)]
pub(crate) struct Group {
    by_wbit: FxHashMap<u32, u32>,
    clean: bool,
}

impl Group {
    /// Whether sums over this group decode to a set of rows.
    pub(crate) fn clean(&self) -> bool {
        self.clean
    }

    /// The row whose weight is `2^b`.
    pub(crate) fn row(&self, b: u32) -> Option<u32> {
        self.by_wbit.get(&b).copied()
    }
}

/// Weights of every row that some write creates.
#[derive(Debug, Default)]
pub(crate) struct Weights {
    groups: FxHashMap<(u16, i16), Group>,
    /// Row to weight exponent, for rows of clean groups only.
    wbit: FxHashMap<u32, u32>,
}

impl Weights {
    pub(crate) fn build(s: &Store) -> Weights {
        // (grp, wbit) per row from every create; `None` when they differ.
        let mut per_row: FxHashMap<u32, Option<(i16, u32)>> = FxHashMap::default();
        let mut unclean: FxHashSet<(u16, i16)> = FxHashSet::default();
        for w in &s.writes {
            if !matches!(w.kind, WKind::Ins | WKind::Ups) {
                continue;
            }
            let tbl = s.rows.get(w.row as usize).map_or(0, |r| r.tbl);
            let key = Some((w.grp, w.wbit));
            let e = per_row.entry(w.row).or_insert(key);
            if *e != key {
                // A row created in two ways: every group it may sit in
                // has a row of unknown weight.
                if let Some((g, _)) = *e {
                    unclean.insert((tbl, g));
                }
                unclean.insert((tbl, w.grp));
                *e = None;
            }
        }
        let mut out = Weights::default();
        let mut rows: Vec<(u32, (i16, u32))> = per_row
            .into_iter()
            .filter_map(|(r, k)| k.map(|k| (r, k)))
            .collect();
        rows.sort_unstable();
        for (row, (grp, wbit)) in rows {
            let tbl = s.rows.get(row as usize).map_or(0, |r| r.tbl);
            let g = out.groups.entry((tbl, grp)).or_insert_with(|| Group {
                by_wbit: FxHashMap::default(),
                clean: true,
            });
            if wbit > MAX_WBIT || g.by_wbit.insert(wbit, row).is_some() {
                g.clean = false;
            }
        }
        for k in unclean {
            out.groups.entry(k).or_default().clean = false;
        }
        for g in out.groups.values().filter(|g| g.clean) {
            for (&b, &row) in &g.by_wbit {
                out.wbit.insert(row, b);
            }
        }
        out
    }

    /// The group `(tbl, grp)`; `None` when no write creates a row in it.
    pub(crate) fn group(&self, tbl: u16, grp: i16) -> Option<&Group> {
        self.groups.get(&(tbl, grp))
    }

    /// The weight exponent of `row`, if it lies in a clean group.
    pub(crate) fn wbit(&self, row: u32) -> Option<u32> {
        self.wbit.get(&row).copied()
    }
}

/// A recorded aggregate value as a non-negative integer: decimal digits,
/// optionally with a leading `+` and a fraction of zeros (`NUMERIC`
/// output). `None` for anything else or a value above `u64::MAX`.
pub(crate) fn parse_int(s: &str) -> Option<u64> {
    let s = s.trim();
    let int = match s.split_once('.') {
        Some((i, frac)) if frac.bytes().all(|b| b == b'0') => i,
        Some(_) => return None,
        None => s,
    };
    let int = int.strip_prefix('+').unwrap_or(int);
    if int.is_empty() || !int.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    int.parse::<u64>().ok()
}

/// Largest correct `SUM(w)` plus one: 63 distinct weights of at most
/// `2^MAX_WBIT` sum to less than `2^63`.
pub(crate) const SUM_LIMIT: u64 = 1 << (MAX_WBIT + 1);

/// Indices of the set bits of `v`, ascending.
pub(crate) fn ones(v: u64) -> impl Iterator<Item = u32> {
    (0..64u32).filter(move |&b| v >> b & 1 == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse() {
        assert_eq!(parse_int("6"), Some(6));
        assert_eq!(parse_int(" +5.00 "), Some(5));
        assert_eq!(parse_int("0"), Some(0));
        assert_eq!(parse_int("18446744073709551615"), Some(u64::MAX));
        assert_eq!(parse_int("18446744073709551616"), None);
        for bad in ["", "5.5", "-1", "x", "+", ".0", "1e3"] {
            assert_eq!(parse_int(bad), None, "{bad}");
        }
        assert_eq!(ones(6).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(ones(1 << 63).collect::<Vec<_>>(), vec![63]);
        assert_eq!(SUM_LIMIT, 1 << 63);
    }
}
