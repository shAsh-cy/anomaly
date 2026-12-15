//! The completion search: every commit assignment, every chain per row,
//! every version choice per read site. The first completion that passes
//! the model makes the history consistent.

use crate::chain::{RowView, row_chains};
use crate::dsg::edges;
use crate::model::Model;
use crate::sites::{Ctx, Site, SiteKind, sites};
use crate::view::{Facts, Status};
use crate::{OracleLimits, OracleVerdict};
use anomaly_history::Mop;

/// The work budget ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TooLarge;

/// Counts every unit of search work against `OracleLimits`: commit
/// assignments, partial chains visited, chain combinations and read-choice
/// combinations. Each unit does work polynomial in the history's size, so
/// the budget bounds the run time.
#[derive(Debug)]
pub(crate) struct Budget {
    left: u64,
}

impl Budget {
    pub fn new(max: u64) -> Budget {
        Budget { left: max }
    }

    pub fn tick(&mut self) -> Result<(), TooLarge> {
        if self.left == 0 {
            return Err(TooLarge);
        }
        self.left -= 1;
        Ok(())
    }
}

/// Advance a mixed-radix counter; `radix[i]` is `lists[i].len()`. Returns
/// false after the last combination.
pub(crate) fn odometer<T>(idx: &mut [usize], lists: &[Vec<T>]) -> bool {
    for (i, list) in idx.iter_mut().zip(lists) {
        *i += 1;
        if *i < list.len() {
            return true;
        }
        *i = 0;
    }
    false
}

/// What a completion must satisfy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Goal {
    /// The model's read rules and graph conditions.
    Model(Model),
    /// Only the read rules of read-uncommitted, the loosest: some
    /// completion explains every recorded result, whatever its graph.
    Explain,
}

impl Goal {
    fn model(self) -> Model {
        match self {
            Goal::Model(m) => m,
            Goal::Explain => Model::ReadUncommitted,
        }
    }

    fn graph_ok(self, n: usize, edges: &[crate::dsg::Edge]) -> bool {
        match self {
            Goal::Model(m) => m.graph_ok(n, edges),
            Goal::Explain => true,
        }
    }
}

/// Decide `facts` against `model`.
pub(crate) fn search(facts: &Facts, model: Model, limits: &OracleLimits) -> OracleVerdict {
    search_goal(facts, Goal::Model(model), limits)
}

/// Decide `facts` against `goal`.
pub(crate) fn search_goal(facts: &Facts, goal: Goal, limits: &OracleLimits) -> OracleVerdict {
    if facts.duplicate_token {
        return OracleVerdict::Inconsistent;
    }
    let unknown: Vec<usize> = (0..facts.txns.len())
        .filter(|&i| facts.txns[i].status == Status::Unknown)
        .collect();
    if facts.txns.len() > limits.max_txns || unknown.len() >= 31 {
        return OracleVerdict::TooLarge;
    }
    let mut budget = Budget::new(limits.max_completions);
    for mask in 0u32..(1u32 << unknown.len()) {
        let mut committed: Vec<bool> = facts.txns.iter().map(|t| t.status == Status::Ok).collect();
        for (bit, &t) in unknown.iter().enumerate() {
            committed[t] = mask & (1 << bit) != 0;
        }
        if budget.tick().is_err() {
            return OracleVerdict::TooLarge;
        }
        match assignment(facts, &committed, goal, &mut budget) {
            Ok(true) => return OracleVerdict::Consistent,
            Ok(false) => {}
            Err(TooLarge) => return OracleVerdict::TooLarge,
        }
    }
    OracleVerdict::Inconsistent
}

/// Whether some completion with this commit assignment passes.
fn assignment(
    facts: &Facts,
    committed: &[bool],
    goal: Goal,
    budget: &mut Budget,
) -> Result<bool, TooLarge> {
    let model = goal.model();
    let mut per_row = Vec::with_capacity(facts.rows.len());
    for row in 0..facts.rows.len() {
        let c = row_chains(facts, committed, model.dirty_ok(), row, budget)?;
        if c.is_empty() {
            return Ok(false);
        }
        per_row.push(c);
    }
    let mut idx = vec![0usize; per_row.len()];
    loop {
        budget.tick()?;
        let views: Vec<RowView> = per_row
            .iter()
            .zip(&idx)
            .map(|(c, &i)| RowView::new(facts, committed, c[i].clone()))
            .collect();
        let ctx = Ctx {
            facts,
            committed,
            dirty_ok: model.dirty_ok(),
            views: &views,
        };
        if reads(&ctx, goal, budget)? {
            return Ok(true);
        }
        if !odometer(&mut idx, &per_row) {
            return Ok(false);
        }
    }
}

/// Whether some choice of versions for the read sites passes.
fn reads(ctx: &Ctx<'_>, goal: Goal, budget: &mut Budget) -> Result<bool, TooLarge> {
    let model = goal.model();
    let all = sites(ctx);
    let mut options = Vec::with_capacity(all.len());
    for s in &all {
        let o = ctx.options(s);
        if o.is_empty() {
            return Ok(false);
        }
        options.push(o);
    }
    let mut idx = vec![0usize; options.len()];
    loop {
        budget.tick()?;
        let picks: Vec<&Vec<Option<usize>>> =
            options.iter().zip(&idx).map(|(o, &i)| &o[i]).collect();
        let snapshot_ok = !model.snapshot_reads() || repeated_reads_agree(ctx, &all, &picks);
        if snapshot_ok && goal.graph_ok(ctx.facts.txns.len(), &edges(ctx, &all, &picks)) {
            return Ok(true);
        }
        if !odometer(&mut idx, &options) {
            return Ok(false);
        }
    }
}

/// Snapshot reads: two predicate reads (`pr` or `agg`) of the same table
/// and predicate in one transaction, with no write of that transaction to
/// the table between them, chose the same version of every row.
fn repeated_reads_agree(ctx: &Ctx<'_>, all: &[Site], picks: &[&Vec<Option<usize>>]) -> bool {
    for (i, a) in all.iter().enumerate() {
        let SiteKind::Pred { pred: pa, .. } = &a.kind else {
            continue;
        };
        for (j, b) in all.iter().enumerate().skip(i + 1) {
            let SiteKind::Pred { pred: pb, .. } = &b.kind else {
                continue;
            };
            if a.txn != b.txn || a.tbl != b.tbl || pa != pb || picks[i] == picks[j] {
                continue;
            }
            let mops = ctx
                .facts
                .txns
                .get(a.txn)
                .map_or(&[][..], |t| t.mops.as_slice());
            let (lo, hi) = (a.mop.min(b.mop), a.mop.max(b.mop));
            let wrote_between = mops
                .iter()
                .enumerate()
                .any(|(k, m)| k > lo && k < hi && is_write(m) && Some(m.tbl()) == a.tbl);
            if !wrote_between {
                return false;
            }
        }
    }
    true
}

fn is_write(m: &Mop) -> bool {
    m.written_token().is_some()
}
