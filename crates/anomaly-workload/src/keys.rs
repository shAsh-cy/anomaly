//! Per-table key space: a small hot set of rows that rotates as rows
//! accumulate writes, as in Elle's list-append generator.

use crate::params::GenParams;
use anomaly_history::rng::SplitMix64;
use anomaly_history::{Family, MAX_WBIT};
use std::collections::VecDeque;

/// What the generator assumes about one row. The generator never learns
/// outcomes, so `inserted` and `deleted` record what it has emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRow {
    /// Primary key, never reused.
    pub id: u64,
    /// Weight exponent, distinct within the table and `grp` (ADR 0013).
    pub wbit: u32,
    /// Partition label.
    pub grp: i16,
    /// `attr` at insert.
    pub attr0: i64,
    /// The single `attr` every monotone `mv` of this row sets (families A
    /// and B). Because every move writes the same value, any version order
    /// the database picks keeps `attr` non-decreasing.
    pub attr1: i64,
    /// An `ins` or `ups` for this row has been emitted.
    pub inserted: bool,
    /// A `del` for this row has been emitted.
    pub deleted: bool,
    /// Writes emitted so far.
    pub writes: u32,
}

/// Key space of one table.
#[derive(Debug, Clone)]
pub(crate) struct TableKeys {
    /// Rows writes and reads are drawn from.
    pub hot: Vec<KeyRow>,
    /// Family B: pre-inserted rows not yet hot.
    pool: VecDeque<KeyRow>,
    /// Per group slot: its current `grp` label and the next free `wbit`.
    /// A slot whose label has used every `wbit` moves to a fresh label, so
    /// a group never holds more than 63 rows (ADR 0013).
    slots: Vec<(i16, u32)>,
}

/// Source of fresh row ids shared by all tables, so ids are unique per
/// history.
#[derive(Debug, Clone)]
pub(crate) struct Ids {
    next: u64,
}

impl Ids {
    pub fn new() -> Self {
        Ids { next: 1 }
    }

    pub fn take(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }
}

impl TableKeys {
    /// Key space for a table; family B fills a pool of `b_rows`
    /// pre-inserted rows and draws its hot set from it.
    pub fn new(family: Family, p: &GenParams, ids: &mut Ids, rng: &mut SplitMix64) -> Self {
        let mut t = TableKeys {
            hot: Vec::new(),
            pool: VecDeque::new(),
            slots: Vec::new(),
        };
        if family == Family::B {
            for _ in 0..p.b_rows {
                let mut row = t.fresh(family, p, ids, rng);
                row.inserted = true;
                t.pool.push_back(row);
            }
            for _ in 0..p.hot_keys {
                if let Some(r) = t.pool.pop_front() {
                    t.hot.push(r);
                }
            }
        } else {
            for _ in 0..p.hot_keys {
                let row = t.fresh(family, p, ids, rng);
                t.hot.push(row);
            }
        }
        t
    }

    /// All family B rows, for the setup transaction.
    pub fn all_rows(&self) -> impl Iterator<Item = &KeyRow> {
        self.hot.iter().chain(self.pool.iter())
    }

    fn fresh(
        &mut self,
        family: Family,
        p: &GenParams,
        ids: &mut Ids,
        rng: &mut SplitMix64,
    ) -> KeyRow {
        let (grp, wbit) = self.slot(p, rng);
        let (attr0, attr1) = if family == Family::D {
            (0, 0)
        } else {
            let half = (p.attr_max / 2).max(1);
            let a0 = draw(rng, half);
            (a0, a0 + 1 + draw(rng, half - 1))
        };
        KeyRow {
            id: ids.take(),
            wbit,
            grp,
            attr0,
            attr1,
            inserted: false,
            deleted: false,
            writes: 0,
        }
    }

    /// Draw a group slot (uniformly when `groups > 1`) and take its next
    /// `wbit`. Slot k starts with label k and moves to label k + n (n
    /// slots) when its 63 weights are used up.
    fn slot(&mut self, p: &GenParams, rng: &mut SplitMix64) -> (i16, u32) {
        let n = p.groups.max(1);
        if self.slots.is_empty() {
            self.slots = (0..n).map(|k| (k, 0)).collect();
        }
        let k = if n > 1 {
            usize::try_from(rng.below(u64::from(n.unsigned_abs()))).unwrap_or(0)
        } else {
            0
        };
        let s = &mut self.slots[k];
        if s.1 > MAX_WBIT {
            // Saturates only past 32,767 labels, about two million rows per
            // table, far beyond any generated history.
            s.0 = s.0.saturating_add(n);
            s.1 = 0;
        }
        let out = (s.0, s.1);
        s.1 += 1;
        out
    }

    /// The `grp` of a hot row chosen uniformly: aggregates and grouped
    /// predicates target a group that currently has rows.
    pub fn hot_group(&self, rng: &mut SplitMix64) -> i16 {
        self.hot.get(self.pick(rng)).map_or(0, |r| r.grp)
    }

    /// Index of a hot row chosen uniformly.
    pub fn pick(&self, rng: &mut SplitMix64) -> usize {
        usize::try_from(rng.below(self.hot.len() as u64)).unwrap_or(0)
    }

    /// Record a write to hot row `i`, retiring it when it has reached the
    /// write limit or was deleted. Family B replaces it from the pool (and
    /// keeps it when the pool is empty); other families mint a new row.
    pub fn wrote(
        &mut self,
        i: usize,
        family: Family,
        p: &GenParams,
        ids: &mut Ids,
        rng: &mut SplitMix64,
    ) {
        let Some(row) = self.hot.get_mut(i) else {
            return;
        };
        row.writes += 1;
        if row.writes < p.writes_per_key && !row.deleted {
            return;
        }
        let next = if family == Family::B {
            self.pool.pop_front()
        } else {
            Some(self.fresh(family, p, ids, rng))
        };
        if let (Some(n), Some(slot)) = (next, self.hot.get_mut(i)) {
            *slot = n;
        }
    }
}

/// Uniform value in `0..=max` (0 when `max` is not positive).
pub(crate) fn draw(rng: &mut SplitMix64, max: i64) -> i64 {
    let n = u64::try_from(max.max(0)).unwrap_or(0) + 1;
    i64::try_from(rng.below(n)).unwrap_or(0)
}
