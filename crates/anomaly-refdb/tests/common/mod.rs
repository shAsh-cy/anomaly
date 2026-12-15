//! White-box checks over ground truth, independent of anomaly-core: a
//! direct serialization graph built from the engine's real version orders
//! and version sets, plus phenomena that need the engine's clocks.
// Test-only helpers: panicking on malformed ground truth is the intent.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod programs;

use anomaly_history::io::History;
use anomaly_history::{Family, Mop, OpType, Token};
use anomaly_refdb::{
    ClientTxn, Endpoint, EngineConfig, GroundTruth, Level, Mutation, RowKey, Seen, run_with_setup,
};
use anomaly_workload::{GenParams, Generator, TxnPlan};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Edge kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum K {
    Ww,
    Wr,
    /// Anti-dependency; `true` when it came from a predicate read of a
    /// row the read did not return.
    Rw(bool),
    Rt,
}

/// Dependency graph over committed transactions.
#[derive(Debug, Default)]
pub struct Graph {
    pub edges: BTreeSet<(u32, u32, K)>,
    pub nodes: BTreeSet<u32>,
}

fn pos(order: &[Token], tok: Token) -> Option<usize> {
    order.iter().position(|t| *t == tok)
}

fn sat_tok(gt: &GroundTruth, tok: Token, p: &anomaly_history::Pred) -> bool {
    gt.versions
        .get(&tok)
        .is_some_and(|v| !v.dead && p.sat(v.attr, v.grp))
}

impl Graph {
    pub fn build(gt: &GroundTruth, realtime: bool) -> Graph {
        let mut g = Graph::default();
        for (i, t) in gt.txns.iter().enumerate() {
            if t.committed {
                g.nodes.insert(u32::try_from(i).unwrap());
            }
        }
        let add = |g: &mut Graph, a: u32, b: u32, k: K| {
            if a != b && g.nodes.contains(&a) && g.nodes.contains(&b) {
                g.edges.insert((a, b, k));
            }
        };
        for order in gt.order.values() {
            for w in order.windows(2) {
                add(
                    &mut g,
                    gt.writer(w[0]).unwrap(),
                    gt.writer(w[1]).unwrap(),
                    K::Ww,
                );
            }
        }
        for (r, t) in gt.txns.iter().enumerate() {
            let r = u32::try_from(r).unwrap();
            if !t.committed {
                continue;
            }
            for rd in &t.reads {
                let seen: BTreeMap<RowKey, Seen> = rd.versions.iter().copied().collect();
                let item_id = rd.id;
                for (row, order) in gt.order.range(
                    RowKey {
                        tbl: rd.tbl,
                        id: 0,
                        dup: 0,
                    }..=RowKey {
                        tbl: rd.tbl,
                        id: u64::MAX,
                        dup: u32::MAX,
                    },
                ) {
                    if rd.pred.is_none() && Some(row.id) != item_id {
                        continue;
                    }
                    let obs = seen.get(row).copied().unwrap_or(Seen::Absent);
                    let at = match obs {
                        Seen::Absent => None,
                        Seen::Version(tok) => {
                            let Some(i) = pos(order, tok) else {
                                continue; // aborted version: G1a, no edges
                            };
                            add(&mut g, gt.writer(tok).unwrap(), r, K::Wr);
                            Some(i)
                        }
                    };
                    let from = at.map_or(0, |i| i + 1);
                    let next = match (&rd.pred, obs) {
                        (None, _) => order.get(from).copied(),
                        (Some(p), Seen::Version(tok)) if sat_tok(gt, tok, p) => {
                            order.get(from).copied()
                        }
                        (Some(p), _) => order[from..].iter().copied().find(|t| sat_tok(gt, *t, p)),
                    };
                    if let Some(n) = next {
                        let returned = rd.pred.is_none()
                            || matches!(obs, Seen::Version(tok) if sat_tok(gt, tok, rd.pred.as_ref().unwrap()));
                        add(&mut g, r, gt.writer(n).unwrap(), K::Rw(!returned));
                    }
                }
            }
        }
        if realtime {
            for &a in &g.nodes.clone() {
                for &b in &g.nodes.clone() {
                    let (x, y) = (&gt.txns[a as usize], &gt.txns[b as usize]);
                    if x.complete_time.unwrap() < y.invoke_time {
                        add(&mut g, a, b, K::Rt);
                    }
                }
            }
        }
        g
    }

    fn succ(&self, allow: &dyn Fn(K) -> bool) -> BTreeMap<u32, Vec<u32>> {
        let mut m: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for &(a, b, k) in &self.edges {
            if allow(k) {
                m.entry(a).or_default().push(b);
            }
        }
        m
    }

    /// Whether the edges allowed by `allow` contain a cycle (Kahn).
    pub fn cyclic(&self, allow: &dyn Fn(K) -> bool) -> bool {
        let succ = self.succ(allow);
        let mut indeg: BTreeMap<u32, usize> = self.nodes.iter().map(|n| (*n, 0)).collect();
        for vs in succ.values() {
            for v in vs {
                *indeg.get_mut(v).unwrap() += 1;
            }
        }
        let mut q: VecDeque<u32> = indeg
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(n, _)| *n)
            .collect();
        let mut seen = 0;
        while let Some(n) = q.pop_front() {
            seen += 1;
            for v in succ.get(&n).into_iter().flatten() {
                let d = indeg.get_mut(v).unwrap();
                *d -= 1;
                if *d == 0 {
                    q.push_back(*v);
                }
            }
        }
        seen != self.nodes.len()
    }

    /// Whether `to` is reachable from `from` over edges allowed by `allow`.
    pub fn reaches(&self, from: u32, to: u32, allow: &dyn Fn(K) -> bool) -> bool {
        reach(&self.succ(allow), from, to)
    }
}

fn reach(succ: &BTreeMap<u32, Vec<u32>>, from: u32, to: u32) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![from];
    while let Some(n) = stack.pop() {
        if n == to {
            return true;
        }
        if seen.insert(n) {
            stack.extend(succ.get(&n).into_iter().flatten().copied());
        }
    }
    false
}

impl Graph {
    /// An anti-dependency `r -> w` closed by a path of edges allowed by
    /// `path` (a cycle with exactly one anti-dependency when `path`
    /// excludes anti-dependencies).
    pub fn single_rw(
        &self,
        rw: &dyn Fn(K) -> bool,
        path: &dyn Fn(K) -> bool,
    ) -> Option<(u32, u32)> {
        let succ = self.succ(path);
        self.edges
            .iter()
            .filter(|(_, _, k)| rw(*k))
            .find(|(a, b, _)| reach(&succ, *b, *a))
            .map(|(a, b, _)| (*a, *b))
    }
}

pub fn data(k: K) -> bool {
    matches!(k, K::Ww | K::Wr)
}
pub fn any_rw(k: K) -> bool {
    matches!(k, K::Rw(_))
}
pub fn all(k: K) -> bool {
    k != K::Rt
}
pub fn all_rt(_: K) -> bool {
    true
}
pub fn data_rt(k: K) -> bool {
    matches!(k, K::Ww | K::Wr | K::Rt)
}

/// Committed reads of versions whose writer did not commit (G1a).
pub fn aborted_reads(gt: &GroundTruth) -> usize {
    observed(gt)
        .filter(|(r, tok)| gt.writer(*tok).is_some_and(|w| w != *r && !gt.committed(w)))
        .count()
}

/// Committed reads of a version that is not its writer's last on the row
/// (G1b).
pub fn intermediate_reads(gt: &GroundTruth) -> usize {
    let mut last: BTreeMap<(u32, RowKey), (u64, Token)> = BTreeMap::new();
    for (tok, v) in &gt.versions {
        let e = last.entry((v.writer, v.row)).or_insert((v.created, *tok));
        if v.created >= e.0 {
            *e = (v.created, *tok);
        }
    }
    observed(gt)
        .filter(|(r, tok)| {
            let v = &gt.versions[tok];
            v.writer != *r && last[&(v.writer, v.row)].1 != *tok
        })
        .count()
}

/// `(reader, token)` for every version observed by a committed reader.
fn observed(gt: &GroundTruth) -> impl Iterator<Item = (u32, Token)> + '_ {
    gt.txns
        .iter()
        .enumerate()
        .filter(|(_, t)| t.committed)
        .flat_map(|(r, t)| {
            t.reads.iter().flat_map(move |rd| {
                rd.versions.iter().filter_map(move |(_, s)| match s {
                    Seen::Version(tok) => Some((u32::try_from(r).unwrap(), *tok)),
                    Seen::Absent => None,
                })
            })
        })
}

/// Reads that observed a version older than one visible at the reader's
/// transaction snapshot (written by someone else): stale within the
/// snapshot. Returns `(reader, mop index)`.
pub fn stale_in_snapshot(gt: &GroundTruth) -> Vec<(u32, usize)> {
    let mut out = Vec::new();
    for (r, t) in gt.txns.iter().enumerate() {
        let (true, Some(s)) = (t.committed, t.snapshot) else {
            continue;
        };
        for rd in &t.reads {
            for (row, seen) in &rd.versions {
                let Some(order) = gt.order.get(row) else {
                    continue;
                };
                let from = match seen {
                    Seen::Version(tok) => pos(order, *tok).map_or(order.len(), |i| i + 1),
                    Seen::Absent => 0,
                };
                let newer = order[from..].iter().any(|tok| {
                    let v = &gt.versions[tok];
                    v.writer as usize != r && v.visible_from.is_some_and(|f| f < s)
                });
                if newer {
                    out.push((u32::try_from(r).unwrap(), rd.mop));
                }
            }
        }
    }
    out
}

/// Reads that observed another transaction's version that was not yet
/// visible at the reader's snapshot clock. Returns `(reader, mop index)`.
pub fn from_future(gt: &GroundTruth) -> Vec<(u32, usize)> {
    let mut out = Vec::new();
    for (r, t) in gt.txns.iter().enumerate() {
        if !t.committed {
            continue;
        }
        for rd in &t.reads {
            let Some(s) = t.snapshot.or(rd.view_ts) else {
                continue;
            };
            for (_, seen) in &rd.versions {
                if let Seen::Version(tok) = seen {
                    let v = &gt.versions[tok];
                    if v.writer as usize != r && v.visible_from.is_none_or(|f| f >= s) {
                        out.push((u32::try_from(r).unwrap(), rd.mop));
                    }
                }
            }
        }
    }
    out
}

/// Two physical rows with one id that were both live at the same time.
pub fn duplicate_rows(gt: &GroundTruth) -> usize {
    gt.order
        .keys()
        .filter(|k| k.dup > 0)
        .filter(|k| {
            let first = RowKey { dup: 0, ..**k };
            gt.order
                .get(&first)
                .is_some_and(|o| !gt.versions[o.last().unwrap()].dead)
        })
        .count()
}

/// Predicate reads in the history that returned a row whose `attr` fails
/// the predicate.
pub fn mismatched_rows(h: &History) -> usize {
    h.ops
        .iter()
        .filter(|o| o.kind == OpType::Ok)
        .flat_map(|o| o.txn.iter())
        .map(|m| match m {
            Mop::Pr {
                pred,
                out: Some(rows),
                ..
            } => rows
                .iter()
                .filter(|r| {
                    pred.lo.is_some_and(|l| r.attr < l) || pred.hi.is_some_and(|h| r.attr > h)
                })
                .count(),
            _ => 0,
        })
        .sum()
}

/// Convert a generated plan.
pub fn client(p: TxnPlan) -> ClientTxn {
    ClientTxn {
        mops: p.txn,
        session: p.session_hint,
        endpoint: p.endpoint.as_deref().and_then(Endpoint::parse),
    }
}

/// Workload run settings.
#[derive(Debug, Clone)]
pub struct Spec {
    pub level: Level,
    pub mutations: Vec<Mutation>,
    pub family: Family,
    pub params: GenParams,
    pub processes: u32,
    pub budget: u64,
    pub replicas: u8,
    pub abort_permille: u16,
    pub info_permille: u16,
    pub replica_apply_permille: u16,
}

impl Spec {
    pub fn new(level: Level, family: Family) -> Spec {
        Spec {
            level,
            mutations: Vec::new(),
            family,
            params: GenParams::default(),
            processes: 4,
            budget: 120,
            replicas: 0,
            abort_permille: 0,
            info_permille: 0,
            replica_apply_permille: 1000,
        }
    }

    pub fn run(&self, seed: u64) -> (History, GroundTruth) {
        let g = Generator::new(self.family, seed, self.params.clone());
        let mut cfg = EngineConfig::new(self.level, g.header(), seed);
        cfg.mutations.clone_from(&self.mutations);
        cfg.replicas = self.replicas;
        cfg.abort_permille = self.abort_permille;
        cfg.info_permille = self.info_permille;
        cfg.replica_apply_permille = self.replica_apply_permille;
        let setup = g.setup();
        run_with_setup(&cfg, setup, g.map(client), self.processes, self.budget)
    }
}

/// Check the ground truth against the level's proscribed phenomena.
pub fn assert_level(level: Level, gt: &GroundTruth, what: &str) {
    let g = Graph::build(gt, true);
    assert!(!g.cyclic(&|k| k == K::Ww), "{what}: G0");
    assert_eq!(duplicate_rows(gt), 0, "{what}: duplicate rows");
    if level == Level::ReadUncommitted {
        return;
    }
    assert_eq!(aborted_reads(gt), 0, "{what}: G1a");
    assert_eq!(intermediate_reads(gt), 0, "{what}: G1b");
    assert!(!g.cyclic(&data), "{what}: G1c");
    if level == Level::ReadCommitted {
        return;
    }
    assert!(!g.cyclic(&data_rt), "{what}: G1c-realtime");
    assert_eq!(g.single_rw(&any_rw, &data_rt), None, "{what}: G-single");
    match level {
        Level::SerializableSnapshotIsolation => {
            assert!(!g.cyclic(&all), "{what}: not serializable");
        }
        Level::StrictTwoPhaseLocking => {
            assert!(!g.cyclic(&all_rt), "{what}: not strictly serializable");
        }
        _ => {}
    }
}
