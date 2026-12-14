//! Read sites of a completion and the versions each may have read.
//!
//! A read site is anything that reads a row version in a committed
//! transaction: an item read, the prior version an applied update (`ap`,
//! `mv`, `del`, `ups`) wrote over (ADR 0010: updates are read-modify-write),
//! an update or delete that matched no live row (it read `absent` or a
//! tombstone), and predicate reads and aggregates (which read one version of
//! every row of the table, Adya's version set). For each site this module
//! lists every choice consistent with the recorded result, the
//! transaction's own writes, and (above read-uncommitted) the ban on
//! aborted and intermediate reads.

use crate::bits::{Expected, parse_expected};
use crate::chain::RowView;
use crate::view::Facts;
use anomaly_history::{AggFn, Mop, Pred, PredRow, Trace};

/// What the site reads.
#[derive(Debug, Clone)]
pub(crate) enum SiteKind {
    /// Item read with its recorded trace (`None`: result unknown).
    Item { row: usize, out: Option<Trace> },
    /// The version an applied update at chain position `pos` wrote over;
    /// fixed by the chain. `out` is an upsert's recorded trace after the
    /// write (`None` for other updates).
    Prior {
        row: usize,
        pos: usize,
        out: Option<Trace>,
    },
    /// An update or delete that was not applied: it read a missing row.
    Noop { row: usize },
    /// Predicate read: one version per row of `rows`.
    Pred {
        rows: Vec<usize>,
        pred: Pred,
        out: PredOut,
    },
}

/// Recorded result of a predicate read or aggregate.
#[derive(Debug, Clone)]
pub(crate) enum PredOut {
    Rows(Option<Vec<PredRow>>),
    Agg(Expected),
}

/// One read site.
#[derive(Debug, Clone)]
pub(crate) struct Site {
    pub txn: usize,
    pub mop: usize,
    pub tbl: Option<u16>,
    pub kind: SiteKind,
}

/// The state of one completion that sites are evaluated against.
pub(crate) struct Ctx<'a> {
    pub facts: &'a Facts,
    pub committed: &'a [bool],
    /// Read-uncommitted: aborted and intermediate versions may be read.
    pub dirty_ok: bool,
    pub views: &'a [RowView],
}

impl Ctx<'_> {
    pub fn is_committed(&self, t: usize) -> bool {
        self.committed.get(t).copied().unwrap_or(false)
    }

    fn view(&self, row: usize) -> Option<&RowView> {
        self.views.get(row)
    }

    /// Position of write `w` in its row's chain, if applied.
    fn applied_pos(&self, w: usize) -> Option<usize> {
        let x = self.facts.writes.get(w)?;
        self.view(x.row)?.pos(w)
    }

    /// Versions transaction `txn` may read on `row` at micro-operation `mop`.
    ///
    /// - After one of its own applied writes to the row, exactly its latest
    ///   such version (its own tombstone after its own delete).
    /// - Otherwise any version older than its own later writes (it cannot
    ///   see the future), and above read-uncommitted only installed
    ///   versions: committed, and the writer's final write to the row.
    pub fn allowed(&self, txn: usize, row: usize, mop: usize) -> Vec<Option<usize>> {
        let Some(view) = self.view(row) else {
            return vec![None];
        };
        let own = self.facts.own_writes(txn, row);
        let mut latest_before = None;
        let mut first_after = view.chain.len();
        for w in own {
            let (Some(x), Some(p)) = (self.facts.writes.get(w), self.applied_pos(w)) else {
                continue;
            };
            if x.mop < mop {
                latest_before = Some(p);
            } else {
                first_after = first_after.min(p);
            }
        }
        if let Some(p) = latest_before {
            return vec![Some(p)];
        }
        let mut out = vec![None];
        for p in 0..first_after {
            if self.dirty_ok || view.installed.get(p).copied().unwrap_or(false) {
                out.push(Some(p));
            }
        }
        out
    }

    /// Whether version `v` of `row` has exactly the trace `trace`.
    fn trace_is(&self, row: usize, v: Option<usize>, trace: &[u64]) -> bool {
        let Some(view) = self.view(row) else {
            return trace.is_empty() && v.is_none();
        };
        let len = v.map_or(0, |p| p + 1);
        len == trace.len()
            && view
                .chain
                .iter()
                .zip(trace)
                .all(|(&w, &tok)| self.facts.writes.get(w).is_some_and(|x| x.tok == tok))
    }

    /// Whether an applied update's prior version may be read: its own, or
    /// (above read-uncommitted) an installed version, else G1a or G1b.
    fn prior_ok(&self, txn: usize, row: usize, prior: Option<usize>) -> bool {
        let Some(p) = prior else { return true };
        let Some(view) = self.view(row) else {
            return false;
        };
        self.dirty_ok
            || view.writer.get(p) == Some(&txn)
            || view.installed.get(p).copied().unwrap_or(false)
    }

    /// Every choice for a site: for item-like sites one-element vectors,
    /// for predicate sites one version per row of the table.
    pub fn options(&self, s: &Site) -> Vec<Vec<Option<usize>>> {
        match &s.kind {
            SiteKind::Item { row, out } => {
                let view = self.view(*row);
                self.allowed(s.txn, *row, s.mop)
                    .into_iter()
                    .filter(|&v| match out {
                        None => true,
                        Some(t) if t.is_empty() => !view.is_some_and(|w| w.live(v)),
                        Some(t) => view.is_some_and(|w| w.live(v)) && self.trace_is(*row, v, t),
                    })
                    .map(|v| vec![v])
                    .collect()
            }
            SiteKind::Prior { row, pos, out } => {
                let prior = pos.checked_sub(1);
                let out_ok = out
                    .as_ref()
                    .is_none_or(|t| self.trace_is(*row, Some(*pos), t));
                if out_ok && self.prior_ok(s.txn, *row, prior) {
                    vec![vec![prior]]
                } else {
                    Vec::new()
                }
            }
            SiteKind::Noop { row } => {
                let view = self.view(*row);
                self.allowed(s.txn, *row, s.mop)
                    .into_iter()
                    .filter(|&v| !view.is_some_and(|w| w.live(v)))
                    .map(|v| vec![v])
                    .collect()
            }
            SiteKind::Pred { rows, pred, out } => self.pred_options(s, rows, pred, out),
        }
    }

    fn pred_options(
        &self,
        s: &Site,
        rows: &[usize],
        pred: &Pred,
        out: &PredOut,
    ) -> Vec<Vec<Option<usize>>> {
        if let PredOut::Rows(Some(rs)) = out {
            let mut ids: Vec<u64> = rs.iter().map(|r| r.id).collect();
            ids.sort_unstable();
            ids.dedup();
            let known = rs.iter().all(|r| {
                s.tbl
                    .and_then(|t| self.facts.row_of(t, r.id))
                    .is_some_and(|row| rows.contains(&row))
            });
            if ids.len() != rs.len() || !known {
                return Vec::new();
            }
        }
        let mut per_row: Vec<Vec<Option<usize>>> = Vec::with_capacity(rows.len());
        for &row in rows {
            let choices: Vec<Option<usize>> = self
                .allowed(s.txn, row, s.mop)
                .into_iter()
                .filter(|&v| self.row_fits(row, v, pred, out))
                .collect();
            if choices.is_empty() {
                return Vec::new();
            }
            per_row.push(choices);
        }
        let mut sets = Vec::new();
        let mut idx = vec![0usize; per_row.len()];
        loop {
            let set: Vec<Option<usize>> = per_row.iter().zip(&idx).map(|(c, &i)| c[i]).collect();
            if let PredOut::Agg(e) = out {
                if self.agg_fits(rows, &set, pred, e) {
                    sets.push(set);
                }
            } else {
                sets.push(set);
            }
            if !crate::search::odometer(&mut idx, &per_row) {
                return sets;
            }
        }
    }

    /// Whether choosing version `v` of `row` agrees with a predicate read's
    /// returned rows: a returned row must be that exact live version, with
    /// the returned `attr`, satisfying the predicate; any other row must not
    /// match.
    fn row_fits(&self, row: usize, v: Option<usize>, pred: &Pred, out: &PredOut) -> bool {
        let PredOut::Rows(Some(rs)) = out else {
            return true;
        };
        let Some(view) = self.view(row) else {
            return false;
        };
        let id = self.facts.rows.get(row).map(|k| k.1);
        match rs.iter().find(|r| Some(r.id) == id) {
            Some(r) => {
                view.live(v)
                    && self.trace_is(row, v, &r.trace)
                    && v.and_then(|p| view.attr.get(p)) == Some(&r.attr)
                    && pred.sat(r.attr, view.grp)
            }
            None => !view.matches(v, pred),
        }
    }

    fn agg_fits(&self, rows: &[usize], set: &[Option<usize>], pred: &Pred, e: &Expected) -> bool {
        let matched: Vec<u32> = rows
            .iter()
            .zip(set)
            .filter_map(|(&row, &v)| {
                let view = self.view(row)?;
                view.matches(v, pred).then_some(view.wbit)
            })
            .collect();
        e.fits(&matched)
    }
}

/// Every read site of the committed transactions in a completion.
pub(crate) fn sites(ctx: &Ctx<'_>) -> Vec<Site> {
    let mut out = Vec::new();
    for (ti, t) in ctx.facts.txns.iter().enumerate() {
        if !ctx.is_committed(ti) {
            continue;
        }
        for (mi, m) in t.mops.iter().enumerate() {
            if let Some(kind) = site_kind(ctx, ti, m) {
                out.push(Site {
                    txn: ti,
                    mop: mi,
                    tbl: Some(m.tbl()),
                    kind,
                });
            }
        }
    }
    out
}

fn site_kind(ctx: &Ctx<'_>, txn: usize, m: &Mop) -> Option<SiteKind> {
    let f = ctx.facts;
    match m {
        Mop::R { tbl, id, out, .. } => Some(SiteKind::Item {
            row: f.row_of(*tbl, *id)?,
            out: out.clone(),
        }),
        Mop::Pr { tbl, pred, out, .. } => Some(SiteKind::Pred {
            rows: f.table_rows(*tbl),
            pred: *pred,
            out: PredOut::Rows(out.clone()),
        }),
        Mop::Agg {
            tbl,
            pred,
            func,
            out,
        } => Some(SiteKind::Pred {
            rows: f.table_rows(*tbl),
            pred: *pred,
            out: PredOut::Agg(match out {
                None => Expected::Unknown,
                Some(s) => parse_expected(*func == AggFn::Count, s),
            }),
        }),
        Mop::Ap { tok, .. }
        | Mop::Mv { tok, .. }
        | Mop::Del { tok, .. }
        | Mop::Ins { tok, .. }
        | Mop::Ups { tok, .. } => {
            let w = *f.by_token.get(tok)?;
            let x = f.writes.get(w)?;
            if x.txn != txn {
                return None;
            }
            // ADR 0010: every update reads the version it replaces. An
            // insert replaces `absent` by definition and reads nothing.
            match (ctx.applied_pos(w), m) {
                (Some(_), Mop::Ins { .. }) => None,
                (Some(pos), _) => Some(SiteKind::Prior {
                    row: x.row,
                    pos,
                    out: match m {
                        Mop::Ups { out, .. } => out.clone(),
                        _ => None,
                    },
                }),
                (None, _) => Some(SiteKind::Noop { row: x.row }),
            }
        }
    }
}
