//! Determinism and the SQL-like meaning of each micro-operation.

mod common;

use anomaly_history::io::write_history;
use anomaly_history::{Family, Mop, OpType, PredRow};
use anomaly_refdb::{
    Action, ClientTxn, Endpoint, Engine, EngineConfig, Fate, Level, Mutation, run,
};
use common::Spec;
use common::programs::{ap, del, ge, header, ins, mv, pr, r, sum, ups};

#[test]
fn same_seed_same_bytes() {
    for level in Level::ALL {
        for family in [Family::A, Family::B, Family::C, Family::D, Family::E] {
            let mut s = Spec::new(level, family);
            s.replicas = 2;
            s.abort_permille = 30;
            s.info_permille = 30;
            s.mutations = vec![Mutation::B7ReplicaLongFork];
            let (h1, g1) = s.run(7);
            let (h2, g2) = s.run(7);
            assert_eq!(write_history(&h1), write_history(&h2));
            assert_eq!(g1, g2);
            let (h3, _) = s.run(8);
            assert_ne!(write_history(&h1), write_history(&h3));
        }
    }
}

/// Run transactions one after another on one client; return completions.
fn serial(level: Level, txns: Vec<Vec<Mop>>) -> Vec<(OpType, Vec<Mop>, Option<String>)> {
    let cfg = EngineConfig::new(level, header(), 0);
    let n = txns.len() as u64;
    let (h, _) = run(&cfg, txns.into_iter().map(ClientTxn::new), 1, n);
    assert_eq!(h.header.target, format!("refdb-{}", level.label()));
    h.ops
        .into_iter()
        .filter(|o| o.kind != OpType::Invoke)
        .map(|o| (o.kind, o.txn, o.error))
        .collect()
}

fn out_r(m: &Mop) -> Vec<u64> {
    match m {
        Mop::R { out: Some(t), .. } | Mop::Ups { out: Some(t), .. } => t.clone(),
        _ => panic!("no trace: {m:?}"),
    }
}

#[test]
fn micro_operation_results() {
    for level in Level::ALL {
        for tbl in [0, 1] {
            let res = serial(
                level,
                vec![
                    vec![ins(tbl, 2, 1, 1), ins(tbl, 1, 2, 0), ap(tbl, 2, 3)],
                    vec![r(tbl, 2), r(tbl, 9), mv(tbl, 1, 4, 2)],
                    vec![pr(tbl, ge(1)), sum(tbl, ge(1)), ups(tbl, 3, 5, 0)],
                    vec![ins(tbl, 2, 6, 0)],
                    vec![ap(tbl, 9, 7), del(tbl, 2, 8), r(tbl, 2)],
                    vec![ups(tbl, 3, 9, 0), pr(tbl, ge(0))],
                ],
            );
            assert_eq!(res[0].0, OpType::Ok);
            assert_eq!(out_r(&res[1].1[0]), [1, 3]);
            assert_eq!(out_r(&res[1].1[1]), Vec::<u64>::new());
            let Mop::Pr {
                out: Some(rows), ..
            } = &res[2].1[0]
            else {
                panic!()
            };
            let want = vec![
                PredRow {
                    id: 1,
                    trace: vec![2, 4],
                    attr: 2,
                },
                PredRow {
                    id: 2,
                    trace: vec![1, 3],
                    attr: 1,
                },
            ];
            assert_eq!(rows, &want, "{level:?} sorted by id");
            let Mop::Agg { out: Some(s), .. } = &res[2].1[1] else {
                panic!()
            };
            assert_eq!(s, "6", "2^1 + 2^2");
            assert_eq!(out_r(&res[2].1[2]), [5]);
            assert_eq!(res[3].0, OpType::Fail);
            assert_eq!(res[3].2.as_deref(), Some("unique-violation"));
            assert_eq!(out_r(&res[4].1[2]), Vec::<u64>::new());
            assert_eq!(out_r(&res[5].1[0]), [5, 9]);
        }
    }
}

#[test]
fn replica_rejects_writes_and_lags() {
    let mut cfg = EngineConfig::new(Level::SnapshotIsolation, header(), 0);
    cfg.replicas = 1;
    let mut e = Engine::new(&cfg, 2);
    e.push(0, ClientTxn::new(vec![ins(0, 1, 1, 0)]));
    let on_replica = |mops| ClientTxn {
        mops,
        session: Some(40),
        endpoint: Some(Endpoint::Replica(0)),
    };
    e.push(1, on_replica(vec![r(0, 1)]));
    e.push(1, on_replica(vec![ap(0, 1, 2)]));
    let step = |e: &mut Engine, slot| {
        e.apply(Action::Step {
            slot,
            fate: Fate::Commit,
        });
    };
    step(&mut e, 0);
    step(&mut e, 0);
    step(&mut e, 1);
    step(&mut e, 1);
    step(&mut e, 1);
    assert!(e.idle(1));
    let (h, gt) = e.snapshot();
    let read = &h
        .ops
        .iter()
        .find(|o| o.kind == OpType::Ok && o.process == 1)
        .unwrap();
    assert_eq!(
        read.txn[0],
        Mop::R {
            tbl: 0,
            id: 1,
            lock: false,
            out: Some(vec![])
        }
    );
    assert_eq!(read.session, 40);
    assert_eq!(read.endpoint.as_deref(), Some("replica-0"));
    let fail = h.ops.iter().find(|o| o.kind == OpType::Fail).unwrap();
    assert_eq!(fail.error.as_deref(), Some("read-only-replica"));
    assert_eq!(e.enabled(), Vec::<Action>::new());
    assert_eq!(gt.replica_orders, vec![Vec::<u32>::new()]);
}

#[test]
fn info_retires_the_process_and_client_abort_fails() {
    let mut cfg = EngineConfig::new(Level::ReadCommitted, header(), 0);
    cfg.info_permille = 1000;
    let (h, gt) = run(
        &cfg,
        (1..4).map(|i| ClientTxn::new(vec![ins(0, i, i, 0)])),
        1,
        3,
    );
    let procs: Vec<u32> = h.ops.iter().map(|o| o.process).collect();
    assert_eq!(procs, [0, 0, 1, 1, 2, 2]);
    assert!(
        gt.txns
            .iter()
            .all(|t| t.committed && t.reported == Some(OpType::Info))
    );
    cfg.info_permille = 0;
    cfg.abort_permille = 1000;
    let (h, gt) = run(
        &cfg,
        (1..3).map(|i| ClientTxn::new(vec![ins(0, i, i, 0)])),
        1,
        2,
    );
    assert!(
        h.ops
            .iter()
            .filter(|o| o.kind == OpType::Fail)
            .all(|o| o.error.as_deref() == Some("client-abort"))
    );
    assert!(gt.order.is_empty());
    assert!(gt.txns.iter().all(|t| !t.committed));
}
