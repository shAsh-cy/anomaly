//! Test support: a history builder and a seeded toy database that
//! produces random histories, serial or with stale snapshot reads.
#![allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::too_many_lines,
    clippy::range_plus_one
)]

use anomaly_core::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::rng::SplitMix64;
use anomaly_history::{
    AggFn, AnomalyClass, CycleBase, Family, Header, Mop, Op, OpType, OrderTag, Pred, PredRow,
    Report, Token, Verdict,
};
use std::collections::BTreeMap;

/// Builds histories op by op. Time advances by 1 per op.
pub struct B {
    pub ops: Vec<Op>,
    family: Family,
    tables: Vec<String>,
}

impl B {
    pub fn new(family: Family) -> B {
        B {
            ops: Vec::new(),
            family,
            tables: vec!["t".into()],
        }
    }

    fn push(&mut self, process: u32, kind: OpType, txn: Vec<Mop>) {
        let index = self.ops.len() as u64;
        self.ops.push(Op {
            index,
            process,
            session: process,
            kind,
            time: index * 10,
            txn,
            endpoint: None,
            error: None,
        });
    }

    /// Invoke with results stripped.
    pub fn begin(&mut self, process: u32, mops: &[Mop]) -> &mut B {
        let stripped = mops.iter().map(strip).collect();
        self.push(process, OpType::Invoke, stripped);
        self
    }

    pub fn end(&mut self, process: u32, kind: OpType, mops: &[Mop]) -> &mut B {
        self.push(process, kind, mops.to_vec());
        self
    }

    /// A committed transaction with no concurrency.
    pub fn ok(&mut self, process: u32, mops: &[Mop]) -> &mut B {
        self.begin(process, mops).end(process, OpType::Ok, mops)
    }

    pub fn history(&self) -> History {
        History {
            header: Header {
                v: anomaly_history::HISTORY_VERSION,
                workload: self.family,
                tables: self.tables.clone(),
                indexed: vec![],
                target: "test".into(),
                seed: 0,
                profile: None,
            },
            ops: self.ops.clone(),
        }
    }
}

pub fn strip(m: &Mop) -> Mop {
    let mut m = m.clone();
    match &mut m {
        Mop::R { out, .. } | Mop::Ups { out, .. } => *out = None,
        Mop::Pr { out, .. } => *out = None,
        Mop::Agg { out, .. } => *out = None,
        _ => {}
    }
    m
}

pub fn r(id: u64, out: &[Token]) -> Mop {
    Mop::R {
        tbl: 0,
        id,
        lock: false,
        out: Some(out.to_vec()),
    }
}
pub fn ap(id: u64, tok: Token) -> Mop {
    Mop::Ap { tbl: 0, id, tok }
}
pub fn mv(id: u64, tok: Token, attr: i64) -> Mop {
    Mop::Mv {
        tbl: 0,
        id,
        tok,
        attr,
    }
}
pub fn ins(id: u64, tok: Token, attr: i64) -> Mop {
    Mop::Ins {
        tbl: 0,
        id,
        tok,
        attr,
        wbit: u32::try_from(id).unwrap(),
        grp: 0,
    }
}
pub fn del(id: u64, tok: Token) -> Mop {
    Mop::Del { tbl: 0, id, tok }
}
pub fn ge(a: i64) -> Pred {
    Pred {
        lo: Some(a),
        hi: None,
        grp: None,
    }
}
pub fn pr(p: Pred, rows: &[(u64, &[Token], i64)]) -> Mop {
    Mop::Pr {
        tbl: 0,
        pred: p,
        lock: false,
        out: Some(
            rows.iter()
                .map(|&(id, t, attr)| PredRow {
                    id,
                    trace: t.to_vec(),
                    attr,
                })
                .collect(),
        ),
    }
}
/// An aggregate; format 2 restricts every aggregate to one group, so a
/// predicate without `grp` gets `grp = 0`, the group of `ins`.
pub fn agg(p: Pred, func: AggFn, v: &str) -> Mop {
    Mop::Agg {
        tbl: 0,
        pred: Pred {
            grp: p.grp.or(Some(0)),
            ..p
        },
        func,
        out: Some(v.into()),
    }
}

/// Check with no clock, so reports are byte-identical.
pub fn run(h: &History) -> Report {
    check(
        h,
        &CheckOptions {
            clock: None,
            ..CheckOptions::default()
        },
    )
}

pub fn verdict(r: &Report, model: &str) -> Verdict {
    r.models.iter().find(|m| m.model == model).unwrap().verdict
}

pub fn has_cycle(r: &Report, base: CycleBase, order: OrderTag) -> bool {
    r.anomalies
        .iter()
        .any(|a| a.class == AnomalyClass::Cycle { base, order })
}

pub fn names(r: &Report) -> Vec<String> {
    r.anomalies.iter().map(|a| a.name.clone()).collect()
}

#[derive(Clone, Debug)]
struct Ver {
    trace: Vec<Token>,
    attr: i64,
    alive: bool,
}

/// Seeded random histories over a toy database. Writes apply to the
/// latest committed state; reads see a snapshot that is the latest one
/// when `stale` is false (a serial, strictly serializable execution) and a
/// random earlier one otherwise. `observe_end` appends a transaction that
/// reads every row's final state.
pub fn random_history(seed: u64, txns: usize, stale: bool, observe_end: bool) -> History {
    let mut g = SplitMix64::new(seed);
    let mut states: Vec<BTreeMap<u64, Ver>> = vec![BTreeMap::new()];
    let mut next_tok: Token = 1;
    let mut events: Vec<(u64, u8, u32, OpType, Vec<Mop>)> = Vec::new();
    let procs = 3u64;
    for i in 0..txns as u64 {
        let snap = if stale {
            g.below(states.len() as u64) as usize
        } else {
            states.len() - 1
        };
        let mut view = states[snap].clone();
        let latest = states.last().unwrap().clone();
        let mut mops = Vec::new();
        let mut writes: Vec<Mop> = Vec::new();
        let mut failed = false;
        for _ in 0..1 + g.below(4) {
            let id = 1 + g.below(4);
            let tok = next_tok;
            match g.below(8) {
                0 | 1 => {
                    let out = view.get(&id).filter(|v| v.alive).map(|v| v.trace.clone());
                    mops.push(r(id, &out.unwrap_or_default()));
                }
                2 | 3 => {
                    let Some(v) = view.get_mut(&id).filter(|v| v.alive) else {
                        continue;
                    };
                    next_tok += 1;
                    v.trace.push(tok);
                    let m = ap(id, tok);
                    mops.push(m.clone());
                    writes.push(m);
                }
                4 => {
                    if view.contains_key(&id) || latest.contains_key(&id) {
                        if view.contains_key(&id) {
                            continue;
                        }
                        failed = true;
                    }
                    next_tok += 1;
                    let attr = g.below(3) as i64;
                    view.insert(
                        id,
                        Ver {
                            trace: vec![tok],
                            attr,
                            alive: true,
                        },
                    );
                    let m = ins(id, tok, attr);
                    mops.push(m.clone());
                    writes.push(m);
                }
                5 => {
                    let Some(v) = view.get_mut(&id).filter(|v| v.alive) else {
                        continue;
                    };
                    next_tok += 1;
                    v.trace.push(tok);
                    v.attr += 1;
                    let m = mv(id, tok, v.attr);
                    mops.push(m.clone());
                    writes.push(m);
                }
                6 => {
                    let p = ge(g.below(3) as i64);
                    let rows: Vec<(u64, Vec<Token>, i64)> = view
                        .iter()
                        .filter(|(_, v)| v.alive && v.attr >= p.lo.unwrap())
                        .map(|(&id, v)| (id, v.trace.clone(), v.attr))
                        .collect();
                    let rr: Vec<(u64, &[Token], i64)> = rows
                        .iter()
                        .map(|(a, b, c)| (*a, b.as_slice(), *c))
                        .collect();
                    if g.chance(1, 2) {
                        mops.push(pr(p, &rr));
                    } else {
                        let sum: u64 = rows.iter().map(|x| 1u64 << x.0).sum();
                        mops.push(agg(p, AggFn::Sum, &sum.to_string()));
                    }
                }
                _ => {
                    if g.chance(1, 3) {
                        let Some(v) = view.get_mut(&id).filter(|v| v.alive) else {
                            continue;
                        };
                        next_tok += 1;
                        v.alive = false;
                        let m = del(id, tok);
                        mops.push(m.clone());
                        writes.push(m);
                    }
                }
            }
        }
        let outcome = if failed {
            OpType::Fail
        } else {
            match g.below(12) {
                0 => OpType::Fail,
                1 => OpType::Info,
                _ => OpType::Ok,
            }
        };
        let applied = outcome == OpType::Ok || (outcome == OpType::Info && g.chance(1, 2));
        if applied {
            let mut st = latest;
            for w in &writes {
                apply(&mut st, w);
            }
            states.push(st);
        }
        let p = (i % procs) as u32;
        let t0 = i * 10;
        let t1 = if stale { t0 + 1 + g.below(25) } else { t0 + 5 };
        let invoke: Vec<Mop> = mops.iter().map(strip).collect();
        events.push((t0, 0, p, OpType::Invoke, invoke));
        let body = if outcome == OpType::Ok {
            mops
        } else {
            mops.iter().map(strip).collect()
        };
        events.push((t1, 1, p, outcome, body));
    }
    if observe_end {
        let last = states.last().unwrap();
        let mops: Vec<Mop> = (1..=4)
            .map(|id| {
                let t = last.get(&id).filter(|v| v.alive).map(|v| v.trace.clone());
                r(id, &t.unwrap_or_default())
            })
            .collect();
        let t0 = txns as u64 * 10 + 100;
        events.push((t0, 0, 99, OpType::Invoke, mops.iter().map(strip).collect()));
        events.push((t0 + 1, 1, 99, OpType::Ok, mops));
    }
    events.sort_by_key(|e| (e.0, e.1));
    let ops = events
        .into_iter()
        .enumerate()
        .map(|(i, (time, _, process, kind, txn))| Op {
            index: i as u64,
            process,
            session: process,
            kind,
            time,
            txn,
            endpoint: None,
            error: None,
        })
        .collect();
    History {
        header: Header {
            v: anomaly_history::HISTORY_VERSION,
            workload: Family::A,
            tables: vec!["t".into()],
            indexed: vec![],
            target: "toy".into(),
            seed,
            profile: None,
        },
        ops,
    }
}

fn apply(st: &mut BTreeMap<u64, Ver>, w: &Mop) {
    match *w {
        Mop::Ins { id, tok, attr, .. } => {
            st.entry(id).or_insert(Ver {
                trace: vec![tok],
                attr,
                alive: true,
            });
        }
        Mop::Ap { id, tok, .. } => {
            if let Some(v) = st.get_mut(&id).filter(|v| v.alive) {
                v.trace.push(tok);
            }
        }
        Mop::Mv { id, tok, attr, .. } => {
            if let Some(v) = st.get_mut(&id).filter(|v| v.alive) {
                v.trace.push(tok);
                v.attr = attr;
            }
        }
        Mop::Del { id, .. } => {
            if let Some(v) = st.get_mut(&id) {
                v.alive = false;
            }
        }
        _ => {}
    }
}
