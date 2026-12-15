//! Public checker entry point. The signature is the contract the CLI, the
//! WASM build and the oracle harness use.
//!
//! Pipeline, each stage timed under its name in `Report::timings`:
//! `parse` (pair transactions, intern rows and tokens), `version-order`,
//! `item-edges`, `predicate-edges` (H1 to H8), `order-edges` (process,
//! session, real time), `scc`, `witness`, `proof` and `report`.

use crate::aggregate;
use crate::budget::{Budget, Clock, Timer};
use crate::ctx::Ctx;
use crate::edges::Edges;
use crate::findings::Findings;
use crate::graph::Graph;
use crate::internal;
use crate::item;
use crate::order;
use crate::pindex::Index;
use crate::predicate;
use crate::report;
use crate::scc::sccs;
use crate::store::Store;
use crate::txn::{self, Txn};
use crate::versions;
use crate::witness;
use anomaly_history::io::History;
use anomaly_history::{Counts, Op, REPORT_VERSION, Report, StageTiming};

/// Checker options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOptions {
    /// Models to report on; empty means every model in `MODELS`.
    pub models: Vec<String>,
    /// Cycle-search budget in milliseconds of wall time; `None` is unlimited.
    /// Needs a clock; the WASM build passes a step budget through
    /// `step_budget` instead, because it has no clock.
    pub budget_ms: Option<u64>,
    /// Cycle-search budget in search steps; `None` is unlimited.
    pub step_budget: Option<u64>,
    /// Clock for stage timings and `budget_ms`. `None` gives zero timings.
    pub clock: Option<Clock>,
}

impl Default for CheckOptions {
    /// Every model, no budget, and the native clock (none on `wasm32`).
    fn default() -> Self {
        CheckOptions {
            models: Vec::new(),
            budget_ms: None,
            step_budget: None,
            clock: Clock::native(),
        }
    }
}

/// Run every inference stage up to and including order edges.
pub(crate) fn infer<'h>(ops: &'h [Op], timer: &mut Timer) -> Ctx<'h> {
    let mut txns = txn::pair(ops);
    let mut s = Store::build(ops, &txns);
    timer.lap("parse");
    let mut f = Findings::default();
    versions::infer(ops, &mut txns, &mut s, &mut f);
    internal::run(ops, &txns, &mut s, &mut f);
    timer.lap("version-order");
    let mut c = Ctx {
        ops,
        txns,
        s,
        e: Edges::default(),
        f,
    };
    item::ww_edges(&mut c);
    item::read_edges(&mut c);
    item::implicit_reads(&mut c);
    timer.lap("item-edges");
    predicate::observe(&mut c);
    let mut idx = Index::build(&c.s);
    predicate::bound_edges(&mut c, &mut idx);
    aggregate::run(&mut c, &mut idx);
    aggregate::internal_predicate(&mut c);
    timer.lap("predicate-edges");
    order::run(&mut c);
    c.e.finish();
    c.f.finish();
    timer.lap("order-edges");
    c
}

/// Check a history.
pub fn check(history: &History, options: &CheckOptions) -> Report {
    let mut timer = Timer::new(options.clock);
    let ops = history.ops.as_slice();
    let c = infer(ops, &mut timer);
    let g = Graph::build(c.txns.len(), &c.e.list);
    let full = sccs(&g, 0xff, None);
    timer.lap("scc");
    let mut budget = Budget::new(options.clock, options.budget_ms, options.step_budget);
    let ok_nodes: Vec<bool> = c.txns.iter().map(Txn::committed).collect();
    let found = witness::search(&g, &ok_nodes, &mut budget);
    timer.lap("witness");
    let anomalies = report::anomalies(&c, &found);
    timer.lap("proof");
    let models = report::verdicts(&options.models, &anomalies, &found.incomplete);
    let weakest_ruled_out = report::weakest(&models);
    let counts = Counts {
        ops: ops.len() as u64,
        txns: c.txns.len() as u64,
        edges: c.e.list.len() as u64,
        predicate_edges: c.e.predicate_count(),
        sccs: full.members.len() as u64,
    };
    timer.lap("report");
    Report {
        v: REPORT_VERSION,
        models,
        weakest_ruled_out,
        anomalies,
        timings: timer
            .stages
            .iter()
            .map(|&(stage, nanos)| StageTiming {
                stage: stage.to_string(),
                nanos,
            })
            .collect(),
        counts,
        budget_exhausted: budget.exhausted(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::{Family, Header, Mop, OpType, Verdict};

    fn op(index: u64, process: u32, kind: OpType, txn: Vec<Mop>) -> Op {
        Op {
            index,
            process,
            session: process,
            kind,
            time: index,
            txn,
            endpoint: None,
            error: None,
        }
    }

    /// Write skew: two concurrent transactions read both keys and each
    /// appends to one.
    pub(crate) fn write_skew() -> History {
        let r = |id, out: &[u64]| Mop::R {
            tbl: 0,
            id,
            lock: false,
            out: Some(out.to_vec()),
        };
        let ap = |id, tok| Mop::Ap { tbl: 0, id, tok };
        let t1 = vec![r(1, &[1]), r(2, &[2]), ap(1, 3)];
        let t2 = vec![r(1, &[1]), r(2, &[2]), ap(2, 4)];
        let seed = vec![ap(1, 1), ap(2, 2)];
        let obs = vec![r(1, &[1, 3]), r(2, &[2, 4])];
        History {
            header: Header {
                v: anomaly_history::HISTORY_VERSION,
                workload: Family::D,
                tables: vec!["t".into()],
                indexed: vec![],
                target: "x".into(),
                seed: 0,
                profile: None,
            },
            ops: vec![
                op(0, 0, OpType::Invoke, seed.clone()),
                op(1, 0, OpType::Ok, seed),
                op(2, 1, OpType::Invoke, t1.clone()),
                op(3, 2, OpType::Invoke, t2.clone()),
                op(4, 1, OpType::Ok, t1),
                op(5, 2, OpType::Ok, t2),
                op(6, 3, OpType::Invoke, obs.clone()),
                op(7, 3, OpType::Ok, obs),
            ],
        }
    }

    #[test]
    fn verdicts_timings_and_budget() {
        let h = write_skew();
        let r = check(&h, &CheckOptions::default());
        let stages: Vec<&str> = r.timings.iter().map(|t| t.stage.as_str()).collect();
        assert_eq!(
            stages,
            [
                "parse",
                "version-order",
                "item-edges",
                "predicate-edges",
                "order-edges",
                "scc",
                "witness",
                "proof",
                "report"
            ]
        );
        assert_eq!(r.models.len(), crate::MODELS.len());
        assert_eq!(r.weakest_ruled_out.as_deref(), Some("repeatable-read"));
        assert_eq!(r.counts.txns, 4);
        assert!(!r.budget_exhausted);
        let tight = CheckOptions {
            models: vec!["serializable".into(), "no-such-model".into()],
            step_budget: Some(1),
            clock: None,
            ..CheckOptions::default()
        };
        let r = check(&h, &tight);
        assert!(r.budget_exhausted);
        assert_eq!(r.models[0].verdict, Verdict::Unknown);
        assert_eq!(r.models[1].verdict, Verdict::Unknown);
        assert!(r.timings.iter().all(|t| t.nanos == 0));
        let none = History {
            ops: Vec::new(),
            ..h
        };
        let r = check(&none, &CheckOptions::default());
        assert!(r.models.iter().all(|m| m.verdict == Verdict::Consistent));
    }

    #[test]
    fn narration_of_a_cycle() {
        let r = check(&write_skew(), &CheckOptions::default());
        let a = r.anomalies.iter().find(|a| a.name == "G2-item").unwrap();
        let text = crate::narrate(&r, a.id).unwrap();
        assert!(
            text.starts_with("G2-item cycle over 2 transactions."),
            "{text}"
        );
        assert!(
            text.contains("read version 2 of row 2 and T2 wrote the later version 4"),
            "{text}"
        );
        assert_eq!(crate::narrate(&r, 999), None);
    }
}
