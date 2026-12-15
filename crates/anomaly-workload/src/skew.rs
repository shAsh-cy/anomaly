//! The `skew` profile of families A and C (ADR 0020): predicate write
//! skew on a few hot `grp` partitions.
//!
//! Each group is split into two `attr` bands, low `0..=3` and high
//! `4..=7`. A transaction picks a table, a hot group and a direction,
//! reads one band of the group with a predicate read or an aggregate,
//! then writes into the other band: it inserts a row there or moves a row
//! of the group into it. Concurrent transactions of opposite directions
//! (and, in family A, two of the same direction) each miss the other's
//! write, which is a predicate anti-dependency cycle: `G2` at snapshot
//! isolation.
//!
//! Family A keeps its exactness conditions: every predicate is
//! `attr >= a`, and every move of a row sets the one `attr1` drawn at its
//! insert, above its insert value, so `attr` is non-decreasing in any
//! version order. Its directions are "read the high band, insert into
//! the low band" and "read the whole group, insert into or move a low
//! row into the high band". Family C reads one band with `BETWEEN` and
//! moves any row of the group to any value of the other band.
//!
//! A group slot holds at most 63 rows (ADR 0013): when its weights are
//! used up it moves to a fresh `grp` label with no rows, both bands at
//! once, so the pairing of bands never spans two labels.

use crate::keys::{Ids, draw};
use anomaly_history::rng::SplitMix64;
use anomaly_history::{AggFn, Family, MAX_WBIT, Mop, Pred, Token};

/// Profile label recorded in the history header.
pub const SKEW: &str = "skew";

/// Lowest `attr` of the high band.
pub const SPLIT: i64 = 4;
/// Highest `attr` of the high band.
pub const TOP: i64 = 7;
/// Hot group slots per table unless `groups` asks for more (at most 4).
pub const HOT_GROUPS: i16 = 2;

/// A row the generator inserted into the current label of a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    id: u64,
    /// Family A: the value every move of the row sets.
    attr1: i64,
    /// Inserted into the low band.
    low: bool,
}

/// One hot group slot: its label, next free weight and rows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Slot {
    grp: i16,
    next_wbit: u32,
    rows: Vec<Row>,
}

/// Generator state of the skew profile.
#[derive(Debug, Clone)]
pub(crate) struct Skew {
    family: Family,
    /// Per table, its hot slots.
    tables: Vec<Vec<Slot>>,
    stride: i16,
}

/// Which band a transaction reads and which it writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dir {
    /// Read the high band (A: `attr >= 4`), write the low band.
    ReadHigh,
    /// Read the low band (A: the whole group), write the high band.
    ReadLow,
}

impl Skew {
    /// State for `tables` tables of `family` (A or C) with `groups` hot
    /// slots asked for (2 to 4 are used).
    pub fn new(family: Family, tables: u16, groups: i16) -> Self {
        let n = groups.clamp(HOT_GROUPS, 4);
        let slots: Vec<Slot> = (0..n)
            .map(|k| Slot {
                grp: k,
                next_wbit: 0,
                rows: Vec::new(),
            })
            .collect();
        Skew {
            family,
            tables: vec![slots; usize::from(tables)],
            stride: n,
        }
    }

    /// One transaction of 2 to 4 micro-operations: one or two reads of a
    /// band, then one or two writes into the other band.
    pub fn plan(&mut self, rng: &mut SplitMix64, ids: &mut Ids, next_tok: &mut Token) -> Vec<Mop> {
        let t = usize::try_from(rng.below(self.tables.len() as u64)).unwrap_or(0);
        let nslots = self.tables.get(t).map_or(1, Vec::len) as u64;
        let k = usize::try_from(rng.below(nslots)).unwrap_or(0);
        let dir = if rng.chance(1, 2) {
            Dir::ReadHigh
        } else {
            Dir::ReadLow
        };
        let tbl = u16::try_from(t).unwrap_or(0);
        let reads = 1 + rng.below(2);
        let writes = 1 + rng.below(2);
        self.make_room(t, k, writes);
        let pred = self.pred(dir, t, k);
        let mut txn = Vec::new();
        let pr_first = rng.chance(1, 2);
        for i in 0..reads {
            txn.push(read(rng, tbl, pred, (i == 0) == pr_first));
        }
        for _ in 0..writes {
            let tok = *next_tok;
            *next_tok += 1;
            txn.push(self.write(rng, ids, dir, (t, k), tok));
        }
        txn
    }

    /// Move slot `k` of table `t` to a fresh label, with no rows, when
    /// `writes` inserts could exceed its 63 weights: a transaction reads
    /// and writes one label.
    fn make_room(&mut self, t: usize, k: usize, writes: u64) {
        let stride = self.stride;
        let Some(slot) = self.tables.get_mut(t).and_then(|s| s.get_mut(k)) else {
            return;
        };
        if u64::from(slot.next_wbit) + writes > u64::from(MAX_WBIT) + 1 {
            // Saturates only past 32,767 labels, far beyond any run.
            slot.grp = slot.grp.saturating_add(stride);
            slot.next_wbit = 0;
            slot.rows.clear();
        }
    }

    fn pred(&self, dir: Dir, t: usize, k: usize) -> Pred {
        let grp = Some(self.tables[t][k].grp);
        match (self.family, dir) {
            (Family::C, Dir::ReadHigh) => Pred {
                lo: Some(SPLIT),
                hi: Some(TOP),
                grp,
            },
            (Family::C, Dir::ReadLow) => Pred {
                lo: Some(0),
                hi: Some(SPLIT - 1),
                grp,
            },
            (_, Dir::ReadHigh) => Pred {
                lo: Some(SPLIT),
                hi: None,
                grp,
            },
            (_, Dir::ReadLow) => Pred {
                lo: Some(0),
                hi: None,
                grp,
            },
        }
    }

    /// Insert a row into the written band, or move a row of the group
    /// there (half of the writes when the group has a row to move).
    fn write(
        &mut self,
        rng: &mut SplitMix64,
        ids: &mut Ids,
        dir: Dir,
        (t, k): (usize, usize),
        tok: Token,
    ) -> Mop {
        let tbl = u16::try_from(t).unwrap_or(0);
        let family = self.family;
        let slot = &mut self.tables[t][k];
        let movable: Vec<usize> = (0..slot.rows.len())
            .filter(|&i| family == Family::C || slot.rows[i].low)
            .collect();
        // Family A moves only upwards, so only into the high band.
        let can_move = !movable.is_empty() && (family != Family::A || dir == Dir::ReadLow);
        if can_move && rng.chance(1, 2) {
            let i = movable[usize::try_from(rng.below(movable.len() as u64)).unwrap_or(0)];
            let row = &slot.rows[i];
            let attr = match (family, dir) {
                (Family::C, Dir::ReadHigh) => draw(rng, SPLIT - 1),
                (Family::C, Dir::ReadLow) => SPLIT + draw(rng, TOP - SPLIT),
                _ => row.attr1,
            };
            return Mop::Mv {
                tbl,
                id: row.id,
                tok,
                attr,
            };
        }
        let low = dir == Dir::ReadHigh;
        let (attr0, attr1) = if low {
            (draw(rng, SPLIT - 1), SPLIT + draw(rng, TOP - SPLIT))
        } else {
            let a0 = SPLIT + draw(rng, TOP - SPLIT - 1);
            (a0, a0 + 1 + draw(rng, TOP - a0 - 1))
        };
        let id = ids.take();
        let wbit = slot.next_wbit;
        slot.next_wbit += 1;
        slot.rows.push(Row { id, attr1, low });
        Mop::Ins {
            tbl,
            id,
            tok,
            attr: attr0,
            wbit,
            grp: slot.grp,
        }
    }
}

fn read(rng: &mut SplitMix64, tbl: u16, pred: Pred, predicate_read: bool) -> Mop {
    if predicate_read {
        return Mop::Pr {
            tbl,
            pred,
            lock: false,
            out: None,
        };
    }
    let func = if rng.chance(1, 3) {
        AggFn::Count
    } else {
        AggFn::Sum
    };
    Mop::Agg {
        tbl,
        pred,
        func,
        out: None,
    }
}
