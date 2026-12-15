use super::*;
use crate::header::{Family, HISTORY_VERSION, Header};
use crate::op::{AggFn, Op, OpType, PredRow};
use crate::pred::Pred;

const P: Pred = Pred {
    lo: None,
    hi: None,
    grp: None,
};

fn header(tables: &[&str]) -> Header {
    Header {
        v: HISTORY_VERSION,
        workload: Family::B,
        tables: tables.iter().map(|t| (*t).to_string()).collect(),
        indexed: vec![tables[0].to_string()],
        target: "refdb-si".into(),
        seed: 9,
        profile: None,
    }
}

fn op(index: u64, process: u32, kind: OpType, txn: Vec<Mop>) -> Op {
    Op {
        index,
        process,
        session: process + 10,
        kind,
        time: index * 10,
        txn,
        endpoint: Some("primary".into()),
        error: None,
    }
}

fn r(tbl: u16, id: u64, out: Option<Vec<u64>>) -> Mop {
    Mop::R {
        tbl,
        id,
        lock: true,
        out,
    }
}

fn ap(id: u64, tok: u64) -> Mop {
    Mop::Ap { tbl: 0, id, tok }
}

fn rd(id: u64, out: Option<Vec<u64>>) -> Mop {
    Mop::R {
        tbl: 0,
        id,
        lock: false,
        out,
    }
}

fn row(id: u64, trace: Vec<u64>) -> PredRow {
    PredRow { id, trace, attr: 0 }
}

fn sample_writes() -> Vec<Mop> {
    vec![
        Mop::Ins {
            tbl: 0,
            id: 1,
            tok: 1,
            attr: 5,
            wbit: 0,
            grp: 0,
        },
        Mop::Ap {
            tbl: 1,
            id: 2,
            tok: 2,
        },
        Mop::Mv {
            tbl: 0,
            id: 1,
            tok: 3,
            attr: 6,
        },
        Mop::Del {
            tbl: 1,
            id: 2,
            tok: 4,
        },
        Mop::Ups {
            tbl: 0,
            id: 3,
            tok: 5,
            attr: 0,
            wbit: 1,
            grp: 0,
            out: Some(vec![5]),
        },
        Mop::Ups {
            tbl: 0,
            id: 4,
            tok: 6,
            attr: 0,
            wbit: 2,
            grp: 0,
            out: None,
        },
    ]
}

fn sample_reads() -> Vec<Mop> {
    vec![
        r(1, 2, Some(vec![])),
        r(0, 9, Some(vec![])),
        r(0, 1, Some(vec![1, 3])),
        r(0, 1, None),
        Mop::Pr {
            tbl: 1,
            pred: P,
            lock: false,
            out: Some(vec![row(2, vec![2]), row(2, vec![])]),
        },
        Mop::Pr {
            tbl: 0,
            pred: P,
            lock: false,
            out: None,
        },
        Mop::Agg {
            tbl: 0,
            pred: P,
            func: AggFn::Count,
            out: Some("2".into()),
        },
    ]
}

/// Uses every micro-operation over two tables with disjoint ids.
fn sample() -> History {
    let writes = sample_writes();
    let reads = sample_reads();
    let mut fail = op(5, 2, OpType::Fail, vec![ap(7, 7)]);
    fail.error = Some("abort".into());
    History {
        header: header(&["t", "u"]),
        ops: vec![
            op(0, 0, OpType::Invoke, writes.clone()),
            op(1, 1, OpType::Invoke, vec![r(0, 1, None)]),
            op(2, 0, OpType::Ok, writes),
            op(3, 1, OpType::Ok, reads),
            op(4, 2, OpType::Invoke, vec![ap(7, 7)]),
            fail,
            op(6, 3, OpType::Invoke, vec![]),
        ],
    }
}

#[test]
fn item_projection_maps_every_mop() {
    let h = sample();
    let p = item_projection(&h).unwrap();
    assert_eq!(p.header.tables, ["elle"]);
    assert_eq!(p.header.workload, Family::D);
    assert_eq!(p.header.indexed, Vec::<String>::new());
    assert_eq!((p.header.target.as_str(), p.header.seed), ("refdb-si", 9));
    assert_eq!(p.ops.len(), h.ops.len());
    for (a, b) in p.ops.iter().zip(&h.ops) {
        assert_eq!(
            (a.index, a.process, a.session, a.kind, a.time),
            (b.index, b.process, b.session, b.kind, b.time)
        );
        assert_eq!((&a.endpoint, &a.error), (&b.endpoint, &b.error));
    }
    let writes = vec![
        ap(1, 1),
        ap(2, 2),
        ap(1, 3),
        ap(2, 4),
        ap(3, 5),
        rd(3, Some(vec![5])),
        ap(4, 6),
    ];
    assert_eq!(p.ops[0].txn, writes);
    assert_eq!(p.ops[1].txn, vec![rd(1, None)]);
    assert_eq!(
        p.ops[3].txn,
        vec![
            rd(9, Some(vec![])),
            rd(1, Some(vec![1, 3])),
            rd(1, None),
            rd(2, Some(vec![2]))
        ]
    );
    assert_eq!(p.ops[6].txn, Vec::<Mop>::new());
}

#[test]
fn key_collisions_are_rejected() {
    let mut h = sample();
    h.ops[1].txn.push(r(1, 1, Some(vec![])));
    assert_eq!(
        item_projection(&h),
        Err(ProjectError::KeyCollision { tbl: 1, id: 1 })
    );
    assert_eq!(
        register_projection(&h),
        Err(ProjectError::KeyCollision { tbl: 1, id: 1 })
    );
    let mut h = sample();
    h.ops[1].txn.push(Mop::Pr {
        tbl: 1,
        pred: P,
        lock: false,
        out: Some(vec![row(3, vec![5])]),
    });
    assert_eq!(
        item_projection(&h),
        Err(ProjectError::KeyCollision { tbl: 1, id: 3 })
    );
}

#[test]
fn register_projection_pairs_and_maps() {
    let h = sample();
    let reg = register_projection(&h).unwrap();
    assert_eq!(reg.txns.len(), 4);
    let w = |key, value| RegOp::Write { key, value };
    let rr = |key, value| RegOp::Read { key, value };
    assert_eq!(
        reg.txns[0],
        RegTxn {
            process: 0,
            session: 10,
            committed: RegOutcome::Committed,
            invoke: 0,
            complete: Some(20),
            ops: vec![w(1, 1), w(2, 2), w(1, 3), w(2, 4), w(3, 5), w(4, 6)],
        }
    );
    assert_eq!(reg.txns[1].committed, RegOutcome::Committed);
    assert_eq!(
        reg.txns[1].ops,
        vec![rr(9, None), rr(1, Some(3)), rr(2, Some(2))]
    );
    assert_eq!(reg.txns[2].committed, RegOutcome::Aborted);
    assert_eq!(reg.txns[3].committed, RegOutcome::Unknown);
    assert_eq!(reg.txns[3].complete, None);
    let text = write_register_text(&reg);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        [
            "p0 s10 committed i0 c20 w(1,1) w(2,2) w(1,3) w(2,4) w(3,5) w(4,6)",
            "p1 s11 committed i10 c30 r(9,init) r(1,3) r(2,2)",
            "p2 s12 aborted i40 c50 w(7,7)",
            "p3 s13 unknown i60 c-",
        ]
    );
}

#[test]
fn register_projection_edge_cases() {
    let mut h = sample();
    // An info completion, and an invocation superseded by another one.
    h.ops = vec![
        op(0, 0, OpType::Invoke, vec![r(0, 1, None)]),
        op(1, 0, OpType::Invoke, vec![ap(5, 5)]),
        op(2, 0, OpType::Info, vec![]),
    ];
    let reg = register_projection(&h).unwrap();
    assert_eq!(reg.txns.len(), 2);
    assert_eq!(reg.txns[0].ops, Vec::<RegOp>::new());
    assert_eq!(reg.txns[0].complete, None);
    assert_eq!(reg.txns[1].committed, RegOutcome::Unknown);
    assert_eq!(reg.txns[1].complete, Some(20));
    h.ops.push(op(3, 0, OpType::Ok, vec![]));
    assert_eq!(
        register_projection(&h),
        Err(ProjectError::UnmatchedCompletion { index: 3 })
    );
    assert_eq!(write_register_text(&RegisterHistory::default()), "");
}

/// Updates that changed nothing are not projected as appends; inserts,
/// observed writes and writes after the transaction made the row live are.
#[test]
fn item_projection_drops_writes_that_did_not_apply() {
    let mv = |id, tok| Mop::Mv {
        tbl: 0,
        id,
        tok,
        attr: 0,
    };
    let ins = |id, tok| Mop::Ins {
        tbl: 0,
        id,
        tok,
        attr: 0,
        wbit: 0,
        grp: 0,
    };
    let del = |id, tok| Mop::Del { tbl: 0, id, tok };
    let writes = vec![
        ap(1, 1),  // row 1 absent, never observed: dropped
        mv(2, 2),  // unobserved: dropped
        ins(3, 3), // inserts always apply: kept
        ap(3, 4),  // row 3 live in this transaction: kept
        del(3, 5), // kept
        ap(3, 6),  // after own delete, unobserved: dropped
        ap(4, 7),  // observed below: kept
        del(2, 8), // unobserved, row never live here: dropped
    ];
    let h = History {
        header: header(&["t"]),
        ops: vec![
            op(0, 0, OpType::Invoke, writes.clone()),
            op(1, 0, OpType::Ok, writes),
            op(2, 1, OpType::Invoke, vec![r(0, 4, None)]),
            op(3, 1, OpType::Ok, vec![r(0, 4, Some(vec![7]))]),
        ],
    };
    let p = item_projection(&h).unwrap();
    let kept = vec![ap(3, 3), ap(3, 4), ap(3, 5), ap(4, 7)];
    assert_eq!(p.ops[0].txn, kept);
    assert_eq!(p.ops[1].txn, kept);
}
