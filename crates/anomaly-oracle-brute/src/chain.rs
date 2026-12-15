//! Per-row chains: the physical order of the tokens applied to a row.
//!
//! A chain is the list of writes whose tokens the row's `trace` column
//! accumulated, in order. The version at position `p` has trace
//! `chain[0..=p]`. Position semantics:
//!
//! - `None` is the unborn version (`absent`).
//! - `Some(p)` where `chain[p]` is a delete is the tombstone.
//! - Every other `Some(p)` is a live version.
//!
//! Every observed trace pins a prefix of the chain, so a chain is the
//! longest observed trace `L` followed by an ordered selection of the writes
//! nobody observed. Unobserved writes cannot sit inside `L`: the trace of
//! the version ending at a token of `L` is exactly that prefix of `L`.

use crate::search::{Budget, TooLarge};
use crate::view::{Facts, WKind};

/// Chains for one row under a commit assignment.
///
/// `dirty_ok` is true only for read-uncommitted. Under every stronger model
/// the writes of transactions that did not commit are undone and never
/// observed (an observation of one is `G1a`), so they are not in any chain.
/// Under read-uncommitted a write of a transaction that did not commit may
/// or may not have been applied.
pub(crate) fn row_chains(
    facts: &Facts,
    committed: &[bool],
    dirty_ok: bool,
    row: usize,
    budget: &mut Budget,
) -> Result<Vec<Vec<usize>>, TooLarge> {
    let Some(longest) = observed_prefix(facts, committed, row) else {
        return Ok(Vec::new());
    };
    for &w in &longest {
        let Some(x) = facts.writes.get(w) else {
            return Ok(Vec::new());
        };
        // A tombstone is never returned by a read.
        if x.kind == WKind::Del {
            return Ok(Vec::new());
        }
        if !dirty_ok && !committed.get(x.txn).copied().unwrap_or(false) {
            return Ok(Vec::new());
        }
    }
    let mut pool = Vec::new();
    let mut mandatory = 0usize;
    for &w in facts.row_writes.get(row).map_or(&[][..], Vec::as_slice) {
        if longest.contains(&w) {
            continue;
        }
        let Some(x) = facts.writes.get(w) else {
            continue;
        };
        let is_committed = committed.get(x.txn).copied().unwrap_or(false);
        if is_committed {
            if !x.kind.may_be_noop() {
                mandatory += 1;
            }
            pool.push(w);
        } else if dirty_ok {
            pool.push(w);
        }
    }
    let mut out = Vec::new();
    let mut chain = longest;
    let mut g = Grow {
        facts,
        committed,
        out: &mut out,
        budget,
    };
    g.grow(&mut chain, &mut pool, mandatory)?;
    Ok(out)
}

/// The longest trace observed on `row` by committed readers, as write ids,
/// if every such trace is a duplicate-free list of tokens written to this
/// row and all of them are prefixes of one another.
fn observed_prefix(facts: &Facts, committed: &[bool], row: usize) -> Option<Vec<usize>> {
    let mut longest: Vec<usize> = Vec::new();
    for o in &facts.observations {
        if o.row != row || !committed.get(o.txn).copied().unwrap_or(false) {
            continue;
        }
        let mut ids = Vec::with_capacity(o.trace.len());
        for tok in &o.trace {
            let w = *facts.by_token.get(tok)?;
            if facts.writes.get(w)?.row != row || ids.contains(&w) {
                return None;
            }
            ids.push(w);
        }
        let n = ids.len().min(longest.len());
        if ids[..n] != longest[..n] {
            return None;
        }
        if ids.len() > longest.len() {
            longest = ids;
        }
    }
    Some(longest)
}

/// Recursive generator of ordered selections from a pool.
struct Grow<'a> {
    facts: &'a Facts,
    committed: &'a [bool],
    out: &'a mut Vec<Vec<usize>>,
    budget: &'a mut Budget,
}

impl Grow<'_> {
    fn grow(
        &mut self,
        chain: &mut Vec<usize>,
        pool: &mut Vec<usize>,
        mandatory_left: usize,
    ) -> Result<(), TooLarge> {
        // Every partial chain visited costs one unit, valid or not, so the
        // number of orderings tried is bounded by the budget.
        self.budget.tick()?;
        if !lifecycle_prefix_ok(self.facts, chain) {
            return Ok(());
        }
        if mandatory_left == 0 && valid_chain(self.facts, self.committed, chain) {
            self.out.push(chain.clone());
        }
        let ends_in_delete = chain
            .last()
            .and_then(|&w| self.facts.writes.get(w))
            .is_some_and(|x| x.kind == WKind::Del);
        if ends_in_delete {
            return Ok(());
        }
        for i in 0..pool.len() {
            let w = pool.remove(i);
            let is_mandatory = self.facts.writes.get(w).is_some_and(|x| {
                !x.kind.may_be_noop() && self.committed.get(x.txn).copied().unwrap_or(false)
            });
            chain.push(w);
            let left = mandatory_left - usize::from(is_mandatory && mandatory_left > 0);
            let r = self.grow(chain, pool, left);
            chain.pop();
            pool.insert(i, w);
            r?;
        }
        Ok(())
    }
}

/// Lifecycle rules that every prefix of a valid chain satisfies: the first
/// token inserts (`ins` or `ups`), `ins` appears only first, and nothing
/// follows a delete.
fn lifecycle_prefix_ok(facts: &Facts, chain: &[usize]) -> bool {
    for (p, &w) in chain.iter().enumerate() {
        let Some(x) = facts.writes.get(w) else {
            return false;
        };
        let first_ok = p > 0 || matches!(x.kind, WKind::Ins { .. } | WKind::Ups { .. });
        let ins_ok = p == 0 || !matches!(x.kind, WKind::Ins { .. });
        let del_ok = x.kind != WKind::Del || p + 1 == chain.len();
        if !(first_ok && ins_ok && del_ok) {
            return false;
        }
    }
    true
}

/// Rules tying a chain to each transaction's own program order:
///
/// - a transaction's tokens on the row appear in micro-operation order;
/// - once a committed transaction's write to the row has been applied, its
///   later writes to the row see the row live and are applied too, unless
///   one of its applied writes was a delete (then they are no-ops).
fn valid_chain(facts: &Facts, committed: &[bool], chain: &[usize]) -> bool {
    let mut txns: Vec<usize> = chain
        .iter()
        .filter_map(|&w| facts.writes.get(w).map(|x| x.txn))
        .collect();
    txns.sort_unstable();
    txns.dedup();
    let Some(row) = chain
        .first()
        .and_then(|&w| facts.writes.get(w))
        .map(|x| x.row)
    else {
        return true;
    };
    for t in txns {
        let own = facts.own_writes(t, row);
        let positions: Vec<Option<usize>> = own
            .iter()
            .map(|w| chain.iter().position(|c| c == w))
            .collect();
        let applied: Vec<usize> = positions.iter().filter_map(|p| *p).collect();
        if applied.windows(2).any(|w| w[0] > w[1]) {
            return false;
        }
        if !committed.get(t).copied().unwrap_or(false) {
            continue;
        }
        let mut seen_applied = false;
        let mut deleted = false;
        for (w, p) in own.iter().zip(&positions) {
            if seen_applied && !deleted && p.is_none() {
                return false;
            }
            if p.is_some() {
                seen_applied = true;
                deleted |= facts.writes.get(*w).is_some_and(|x| x.kind == WKind::Del);
            }
        }
    }
    true
}

/// A chain with the derived facts every later stage needs.
#[derive(Debug, Clone)]
pub(crate) struct RowView {
    pub chain: Vec<usize>,
    /// Writing transaction per position.
    pub writer: Vec<usize>,
    /// `attr` of the version at each position (a tombstone keeps the last).
    pub attr: Vec<i64>,
    /// Whether the position is a tombstone.
    pub del: Vec<bool>,
    /// Installed versions: the final applied write of a committed writer.
    pub installed: Vec<bool>,
    /// Partition label and weight exponent, fixed by the inserting token.
    pub grp: i16,
    pub wbit: u32,
}

impl RowView {
    pub fn new(facts: &Facts, committed: &[bool], chain: Vec<usize>) -> RowView {
        let n = chain.len();
        let mut v = RowView {
            writer: Vec::with_capacity(n),
            attr: Vec::with_capacity(n),
            del: Vec::with_capacity(n),
            installed: vec![false; n],
            grp: 0,
            wbit: 0,
            chain,
        };
        let mut attr = 0i64;
        for (p, &w) in v.chain.iter().enumerate() {
            let Some(x) = facts.writes.get(w) else {
                continue;
            };
            match x.kind {
                WKind::Ins { attr: a, wbit, grp } | WKind::Ups { attr: a, wbit, grp } if p == 0 => {
                    attr = a;
                    v.wbit = wbit;
                    v.grp = grp;
                }
                // ADR 0010: an updating `ups` keeps `attr`, as `ap` does.
                // (`ins` never sits past position 0 in a valid chain.)
                WKind::Ins { attr: a, .. } | WKind::Mv { attr: a } => {
                    attr = a;
                }
                WKind::Ap | WKind::Del | WKind::Ups { .. } => {}
            }
            v.writer.push(x.txn);
            v.attr.push(attr);
            v.del.push(x.kind == WKind::Del);
        }
        for p in 0..n {
            let t = v.writer[p];
            let last_of_writer = !v.writer[p + 1..].contains(&t);
            v.installed[p] = last_of_writer && committed.get(t).copied().unwrap_or(false);
        }
        v
    }

    /// Whether version `v` is a live row.
    pub fn live(&self, v: Option<usize>) -> bool {
        v.is_some_and(|p| !self.del.get(p).copied().unwrap_or(true))
    }

    /// Whether version `v` matches `pred` (live and satisfies it).
    pub fn matches(&self, v: Option<usize>, pred: &anomaly_history::Pred) -> bool {
        self.live(v) && v.is_some_and(|p| self.attr.get(p).is_some_and(|&a| pred.sat(a, self.grp)))
    }

    /// Position of write `w` in the chain.
    pub fn pos(&self, w: usize) -> Option<usize> {
        self.chain.iter().position(|&c| c == w)
    }
}
