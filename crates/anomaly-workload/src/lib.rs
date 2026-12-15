//! Seeded workload generators for families A to E (SPEC section 6).
//!
//! A [`Generator`] is an infinite iterator of [`TxnPlan`]s. Output depends
//! only on the family, the seed and the parameters (R4): the only source of
//! randomness is [`SplitMix64`], and no hash-map order reaches the output.
//!
//! Guarantees, for every family:
//! - write tokens are unique across the setup transaction and every plan;
//! - row ids are never reused, and every row of a table has its own `wbit`;
//! - the first write to a row that was not pre-inserted is `ins` (or an
//!   inserting `ups` in families A and C);
//! - a transaction holds 1 to `max_mops` (at most 6) micro-operations.
//!
//! Per family: A uses `attr >= a` predicates, aggregates, occasional `ups`
//! and occasional locking reads; every `mv` of a row sets the same value,
//! above its insert value, so `attr` is non-decreasing in any version
//! order. B pre-inserts all rows in [`Generator::setup`], then appends,
//! moves (same rule as A), deletes and reads with `attr <= b`. C moves to
//! arbitrary values and uses `BETWEEN`. D is Elle list-append on one table.
//! E is A or D with transactions routed to `primary`, `pooler` or a
//! `replica-N` endpoint; only read-only transactions without locking reads
//! go to replicas.
//!
//! Families A and C also have a `skew` [`Profile`] (ADR 0020): predicate
//! write skew on a few hot groups, recorded as `profile: "skew"` in the
//! header. The default profile's output does not depend on it.
#![forbid(unsafe_code)]

mod keys;
mod mix;
mod params;
mod skew;

pub use params::{GenParams, MAX_MOPS, MAX_SETUP_MOPS, POOLER, PRIMARY, REPLICA_PREFIX, TxnPlan};

use anomaly_history::rng::SplitMix64;
use anomaly_history::{Family, HISTORY_VERSION, Header, Mop, Token};
use keys::{Ids, TableKeys};
use mix::Ctx;
use skew::Skew;

/// A workload profile: the random mix of a family, or a targeted shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    /// The family's random mix (no `profile` in the header).
    #[default]
    Random,
    /// Predicate write skew on hot groups, families A and C only.
    Skew,
}

impl Profile {
    /// Parse `random` or `skew`.
    pub fn parse(s: &str) -> Option<Profile> {
        match s {
            "random" => Some(Profile::Random),
            skew::SKEW => Some(Profile::Skew),
            _ => None,
        }
    }

    /// Label used on the command line, `random` or `skew`.
    pub fn label(self) -> &'static str {
        match self {
            Profile::Random => "random",
            Profile::Skew => skew::SKEW,
        }
    }

    /// The header's `profile` field: `None` for the default mix.
    pub fn header_label(self) -> Option<String> {
        match self {
            Profile::Random => None,
            Profile::Skew => Some(skew::SKEW.to_string()),
        }
    }

    /// Whether `family` has this profile.
    pub fn supports(self, family: Family) -> bool {
        self == Profile::Random || matches!(family, Family::A | Family::C)
    }
}

/// Seeded transaction generator for one workload family.
#[derive(Debug, Clone)]
pub struct Generator {
    family: Family,
    seed: u64,
    params: GenParams,
    rng: SplitMix64,
    tables: Vec<TableKeys>,
    ids: Ids,
    next_tok: Token,
    setup: Option<Vec<Mop>>,
    skew: Option<Skew>,
}

impl Generator {
    /// Generator for `family` seeded with `seed`. Parameters are clamped to
    /// their valid ranges.
    pub fn new(family: Family, seed: u64, params: GenParams) -> Self {
        let params = params.clamped(family);
        let shape = GenParams::shape(family, &params);
        let mut rng = SplitMix64::new(seed);
        let mut ids = Ids::new();
        let n = GenParams::tables_for(family, &params);
        let tables: Vec<TableKeys> = (0..n)
            .map(|_| TableKeys::new(shape, &params, &mut ids, &mut rng))
            .collect();
        let mut g = Generator {
            family,
            seed,
            params,
            rng,
            tables,
            ids,
            next_tok: 1,
            setup: None,
            skew: None,
        };
        if shape == Family::B {
            g.setup = Some(g.build_setup());
        }
        g
    }

    /// Generator for `family` with a workload profile. `None` when the
    /// family does not have the profile (`skew` is for A and C). The
    /// random profile is [`Generator::new`], byte for byte.
    pub fn with_profile(
        family: Family,
        seed: u64,
        params: GenParams,
        profile: Profile,
    ) -> Option<Self> {
        if !profile.supports(family) {
            return None;
        }
        let mut g = Generator::new(family, seed, params);
        if profile == Profile::Skew {
            let tables = u16::try_from(g.tables.len()).unwrap_or(u16::MAX);
            g.skew = Some(Skew::new(family, tables, g.params.groups));
        }
        Some(g)
    }

    /// The workload profile.
    pub fn profile(&self) -> Profile {
        if self.skew.is_some() {
            Profile::Skew
        } else {
            Profile::Random
        }
    }

    fn build_setup(&mut self) -> Vec<Mop> {
        let mut mops = Vec::new();
        for (t, keys) in self.tables.iter().enumerate() {
            for row in keys.all_rows() {
                mops.push(Mop::Ins {
                    tbl: u16::try_from(t).unwrap_or(u16::MAX),
                    id: row.id,
                    tok: self.next_tok,
                    attr: row.attr0,
                    wbit: row.wbit,
                    grp: row.grp,
                });
                self.next_tok += 1;
            }
        }
        mops
    }

    /// Table names: `anomaly_<family><pair>` and `anomaly_<family><pair>_ix`
    /// for each pair (family D: one plain table).
    pub fn table_names(&self) -> Vec<String> {
        let letter = family_letter(self.family);
        (0..self.tables.len())
            .map(|t| {
                let suffix = if t % 2 == 1 { "_ix" } else { "" };
                format!("anomaly_{letter}{}{suffix}", t / 2)
            })
            .collect()
    }

    /// History header for this workload. `target` is left as `unset` for
    /// the runner to fill in.
    pub fn header(&self) -> Header {
        let tables = self.table_names();
        let indexed = tables
            .iter()
            .filter(|n| n.ends_with("_ix"))
            .cloned()
            .collect();
        Header {
            v: HISTORY_VERSION,
            workload: self.family,
            tables,
            indexed,
            target: "unset".into(),
            seed: self.seed,
            profile: self.profile().header_label(),
        }
    }

    /// Family B: the transaction that pre-inserts every row, to run alone
    /// before the workload. `None` for other families.
    pub fn setup(&self) -> Option<Vec<Mop>> {
        self.setup.clone()
    }

    /// The parameters after clamping.
    pub fn params(&self) -> &GenParams {
        &self.params
    }

    /// Next transaction.
    pub fn next_plan(&mut self) -> TxnPlan {
        if let Some(s) = self.skew.as_mut() {
            let txn = s.plan(&mut self.rng, &mut self.ids, &mut self.next_tok);
            return TxnPlan {
                txn,
                session_hint: None,
                endpoint: None,
            };
        }
        let shape = GenParams::shape(self.family, &self.params);
        let n = 1 + self.rng.below(u64::from(self.params.max_mops));
        let mut ctx = Ctx {
            shape,
            p: &self.params,
            rng: &mut self.rng,
            tables: &mut self.tables,
            ids: &mut self.ids,
            next_tok: &mut self.next_tok,
        };
        let txn: Vec<Mop> = (0..n).map(|_| ctx.mop()).collect();
        let endpoint = if self.family == Family::E {
            Some(self.endpoint(&txn))
        } else {
            None
        };
        TxnPlan {
            txn,
            session_hint: None,
            endpoint,
        }
    }

    fn endpoint(&mut self, txn: &[Mop]) -> String {
        let read_only = txn.iter().all(|m| match m {
            Mop::R { lock, .. } | Mop::Pr { lock, .. } => !lock,
            Mop::Agg { .. } => true,
            _ => false,
        });
        let replicas = if read_only { self.params.replicas } else { 0 };
        let choice = self.rng.below(2 + u64::from(replicas));
        match choice {
            0 => PRIMARY.to_string(),
            1 => POOLER.to_string(),
            r => format!("{REPLICA_PREFIX}{}", r - 2),
        }
    }
}

impl Iterator for Generator {
    type Item = TxnPlan;

    fn next(&mut self) -> Option<TxnPlan> {
        Some(self.next_plan())
    }
}

fn family_letter(f: Family) -> char {
    match f {
        Family::A => 'a',
        Family::B => 'b',
        Family::C => 'c',
        Family::D => 'd',
        Family::E => 'e',
    }
}

#[cfg(test)]
mod skew_tests;
#[cfg(test)]
mod tests;
