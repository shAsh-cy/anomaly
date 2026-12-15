//! Micro-operation mixes for families A to D (SPEC section 6).

use crate::keys::{Ids, KeyRow, TableKeys, draw};
use crate::params::GenParams;
use anomaly_history::rng::SplitMix64;
use anomaly_history::{AggFn, Family, Mop, Pred, Token};

/// Mutable generator state a mix draws from.
pub(crate) struct Ctx<'a> {
    pub shape: Family,
    pub p: &'a GenParams,
    pub rng: &'a mut SplitMix64,
    pub tables: &'a mut [TableKeys],
    pub ids: &'a mut Ids,
    pub next_tok: &'a mut Token,
}

/// What kind of micro-operation to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    PredRead,
    Agg,
    Append,
    Move,
    Upsert,
    Delete,
}

impl Ctx<'_> {
    /// Draw one micro-operation of the family's mix.
    pub fn mop(&mut self) -> Mop {
        let kind = self.kind();
        let t = self.table();
        match kind {
            Kind::Read => self.read(t),
            Kind::PredRead => Mop::Pr {
                tbl: t,
                pred: self.pred(t, false),
                lock: self.lock_flag(),
                out: None,
            },
            Kind::Agg => Mop::Agg {
                tbl: t,
                pred: self.pred(t, true),
                func: if self.rng.chance(1, 2) {
                    AggFn::Count
                } else {
                    AggFn::Sum
                },
                out: None,
            },
            Kind::Append | Kind::Move | Kind::Upsert | Kind::Delete => self.write(t, kind),
        }
    }

    fn kind(&mut self) -> Kind {
        let roll = self.rng.below(100);
        match self.shape {
            Family::D => {
                if roll < 50 {
                    Kind::Read
                } else {
                    Kind::Append
                }
            }
            Family::B => match roll {
                0..30 => Kind::Append,
                30..50 => Kind::Move,
                50..62 => Kind::Delete,
                _ => Kind::PredRead,
            },
            // A, C (and E resolved to its base before this point).
            _ => match roll {
                0..22 => Kind::Read,
                22..37 => Kind::PredRead,
                37..47 => Kind::Agg,
                47..72 => Kind::Append,
                72..90 => Kind::Move,
                _ => Kind::Upsert,
            },
        }
    }

    fn table(&mut self) -> u16 {
        let n = self.tables.len() as u64;
        u16::try_from(self.rng.below(n)).unwrap_or(0)
    }

    fn lock_flag(&mut self) -> bool {
        self.shape == Family::A && self.rng.chance(1, 10)
    }

    fn read(&mut self, t: u16) -> Mop {
        let keys = &self.tables[usize::from(t)];
        let i = keys.pick(self.rng);
        let id = keys.hot[i].id;
        Mop::R {
            tbl: t,
            id,
            lock: self.lock_flag(),
            out: None,
        }
    }

    /// Predicate shape per family: A `attr >= a`, B `attr <= b`, C
    /// `BETWEEN`. Aggregates always add `grp = g` (ADR 0013); with
    /// `groups > 1` a third of predicate reads do. The group is that of a
    /// hot row of the table.
    fn pred(&mut self, t: u16, agg: bool) -> Pred {
        let max = self.p.attr_max;
        let grp = if agg || (self.p.groups > 1 && self.rng.chance(1, 3)) {
            Some(self.tables[usize::from(t)].hot_group(self.rng))
        } else {
            None
        };
        match self.shape {
            Family::B => Pred {
                lo: None,
                hi: Some(draw(self.rng, max)),
                grp,
            },
            Family::C => {
                let a = draw(self.rng, max);
                let b = draw(self.rng, max);
                Pred {
                    lo: Some(a.min(b)),
                    hi: Some(a.max(b)),
                    grp,
                }
            }
            _ => Pred {
                lo: Some(draw(self.rng, max)),
                hi: None,
                grp,
            },
        }
    }

    fn token(&mut self) -> Token {
        let t = *self.next_tok;
        *self.next_tok += 1;
        t
    }

    fn write(&mut self, t: u16, kind: Kind) -> Mop {
        let ti = usize::from(t);
        let i = self.tables[ti].pick(self.rng);
        let tok = self.token();
        let shape = self.shape;
        let c_attr = draw(self.rng, self.p.attr_max);
        let first_ups = self.rng.chance(1, 4);
        let row = &mut self.tables[ti].hot[i];
        let mop = row_write(t, row, tok, kind, shape, c_attr, first_ups);
        self.tables[ti].wrote(i, shape, self.p, self.ids, self.rng);
        mop
    }
}

/// Build the write for one row and update the generator's view of it. The
/// first write to a row that was not pre-inserted is `ins` (or, in A and C,
/// sometimes an inserting `ups`).
fn row_write(
    tbl: u16,
    row: &mut KeyRow,
    tok: Token,
    kind: Kind,
    shape: Family,
    c_attr: i64,
    first_ups: bool,
) -> Mop {
    let id = row.id;
    if !row.inserted {
        row.inserted = true;
        if kind == Kind::Upsert || (shape != Family::D && first_ups) {
            return ups(tbl, row, tok);
        }
        return Mop::Ins {
            tbl,
            id,
            tok,
            attr: row.attr0,
            wbit: row.wbit,
            grp: row.grp,
        };
    }
    match kind {
        Kind::Move => {
            let attr = if shape == Family::C {
                c_attr
            } else {
                row.attr1
            };
            Mop::Mv { tbl, id, tok, attr }
        }
        Kind::Upsert => ups(tbl, row, tok),
        Kind::Delete => {
            row.deleted = true;
            Mop::Del { tbl, id, tok }
        }
        _ => Mop::Ap { tbl, id, tok },
    }
}

fn ups(tbl: u16, row: &KeyRow, tok: Token) -> Mop {
    Mop::Ups {
        tbl,
        id: row.id,
        tok,
        attr: row.attr0,
        wbit: row.wbit,
        grp: row.grp,
        out: None,
    }
}
