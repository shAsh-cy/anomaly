//! One behavioural suite for every interactive target: each
//! micro-operation, unique violation, missing rows, exact weights and
//! locking reads where declared.

use anomaly_history::{AggFn, Mop, Pred, PredRow};
use anomaly_target::{EndpointKind, Isolation, MopKind, Session, Target, TxnOutcome};

fn ok(o: TxnOutcome) -> Vec<Mop> {
    match o {
        TxnOutcome::Ok(m) => m,
        other => panic!("expected ok, got {other:?}"),
    }
}

fn r(tbl: u16, id: u64) -> Mop {
    Mop::R {
        tbl,
        id,
        lock: false,
        out: None,
    }
}

fn pred(lo: Option<i64>, hi: Option<i64>, grp: Option<i16>) -> Pred {
    Pred { lo, hi, grp }
}

fn out_r(m: &Mop) -> Vec<u64> {
    match m {
        Mop::R { out: Some(t), .. } | Mop::Ups { out: Some(t), .. } => t.clone(),
        other => panic!("no trace in {other:?}"),
    }
}

fn out_pr(m: &Mop) -> Vec<PredRow> {
    match m {
        Mop::Pr {
            out: Some(rows), ..
        } => rows.clone(),
        other => panic!("no rows in {other:?}"),
    }
}

fn out_agg(m: &Mop) -> String {
    match m {
        Mop::Agg { out: Some(v), .. } => v.clone(),
        other => panic!("no value in {other:?}"),
    }
}

/// Tokens are offset per table so every write in the run is unique.
#[allow(clippy::too_many_lines)] // one scenario, step by step
async fn table_suite(s: &mut Box<dyn Session>, tbl: u16, level: Isolation, locks: bool) {
    let t = u64::from(tbl) * 1000;
    let done = ok(s
        .execute(
            &[
                Mop::Ins {
                    tbl,
                    id: 1,
                    tok: t + 1,
                    attr: 5,
                    wbit: 0,
                    grp: 0,
                },
                Mop::Ins {
                    tbl,
                    id: 2,
                    tok: t + 2,
                    attr: 10,
                    wbit: 1,
                    grp: 1,
                },
            ],
            level,
        )
        .await);
    assert_eq!(done.len(), 2);
    let done = ok(s
        .execute(
            &[
                Mop::Ap {
                    tbl,
                    id: 1,
                    tok: t + 3,
                },
                Mop::Mv {
                    tbl,
                    id: 2,
                    tok: t + 4,
                    attr: 20,
                },
                r(tbl, 1),
                r(tbl, 9),
            ],
            level,
        )
        .await);
    assert_eq!(out_r(&done[2]), vec![t + 1, t + 3]);
    assert_eq!(out_r(&done[3]), Vec::<u64>::new());
    let q = |p| Mop::Pr {
        tbl,
        pred: p,
        lock: false,
        out: None,
    };
    let done = ok(s
        .execute(
            &[
                q(pred(Some(5), None, None)),
                q(pred(None, Some(10), None)),
                q(pred(Some(0), Some(30), Some(1))),
            ],
            level,
        )
        .await);
    let all = out_pr(&done[0]);
    assert_eq!(all.iter().map(|p| p.id).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(
        all[1],
        PredRow {
            id: 2,
            trace: vec![t + 2, t + 4],
            attr: 20
        }
    );
    assert_eq!(
        out_pr(&done[1]).iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(
        out_pr(&done[2]).iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![2]
    );
    let agg = |p, func| Mop::Agg {
        tbl,
        pred: p,
        func,
        out: None,
    };
    let done = ok(s
        .execute(
            &[
                agg(pred(Some(0), None, Some(0)), AggFn::Sum),
                agg(pred(Some(6), None, Some(1)), AggFn::Count),
                agg(pred(Some(99), None, Some(0)), AggFn::Sum),
                agg(pred(Some(0), None, Some(1)), AggFn::Sum),
            ],
            level,
        )
        .await);
    assert_eq!(out_agg(&done[0]), "1");
    assert_eq!(out_agg(&done[1]), "1");
    assert_eq!(out_agg(&done[2]), "0");
    assert_eq!(out_agg(&done[3]), "2");
    // An aggregate is always restricted to one group (ADR 0013).
    let whole = s
        .execute(&[agg(pred(Some(0), None, None), AggFn::Sum)], level)
        .await;
    assert!(matches!(whole, TxnOutcome::Fail { .. }), "{whole:?}");
    let ups = |id, tok, wbit| Mop::Ups {
        tbl,
        id,
        tok,
        attr: 1,
        wbit,
        grp: 0,
        out: None,
    };
    let done = ok(s
        .execute(&[ups(1, t + 5, 7), ups(3, t + 6, 2)], level)
        .await);
    assert_eq!(out_r(&done[0]), vec![t + 1, t + 3, t + 5]);
    assert_eq!(out_r(&done[1]), vec![t + 6]);
    let dup = s
        .execute(
            &[Mop::Ins {
                tbl,
                id: 1,
                tok: t + 7,
                attr: 0,
                wbit: 9,
                grp: 0,
            }],
            level,
        )
        .await;
    assert_eq!(
        dup,
        TxnOutcome::Fail {
            error: "unique-violation".into()
        }
    );
    let done = ok(s
        .execute(
            &[
                Mop::Del {
                    tbl,
                    id: 3,
                    tok: t + 8,
                },
                r(tbl, 3),
            ],
            level,
        )
        .await);
    assert_eq!(out_r(&done[1]), Vec::<u64>::new());
    let missing = s
        .execute(
            &[Mop::Ap {
                tbl,
                id: 99,
                tok: t + 9,
            }],
            level,
        )
        .await;
    assert_eq!(
        missing,
        TxnOutcome::Fail {
            error: "row-missing".into()
        }
    );
    ok(s.execute(
        &[
            Mop::Ins {
                tbl,
                id: 4,
                tok: t + 10,
                attr: 0,
                wbit: 62,
                grp: 2,
            },
            Mop::Ins {
                tbl,
                id: 5,
                tok: t + 11,
                attr: 0,
                wbit: 0,
                grp: 2,
            },
        ],
        level,
    )
    .await);
    let done = ok(s
        .execute(&[agg(pred(None, None, Some(2)), AggFn::Sum)], level)
        .await);
    // 2^62 + 1 is not a double: the sum is exact end to end.
    assert_eq!(out_agg(&done[0]), "4611686018427387905");
    if locks {
        let done = ok(s
            .execute(
                &[
                    Mop::R {
                        tbl,
                        id: 1,
                        lock: true,
                        out: None,
                    },
                    Mop::Pr {
                        tbl,
                        pred: pred(Some(0), None, None),
                        lock: true,
                        out: None,
                    },
                ],
                level,
            )
            .await);
        assert_eq!(out_r(&done[0]).len(), 3);
        // Rows 1, 2, 4 and 5 (row 3 was deleted).
        assert_eq!(out_pr(&done[1]).len(), 4);
    }
}

/// Run the suite at `level` on every table of `tables`.
pub async fn run(target: &dyn Target, tables: &[String], level: Isolation) {
    target.teardown(tables).await.unwrap();
    target.init(tables).await.unwrap();
    assert!(target.has_sentinel().await.unwrap());
    let caps = target.capabilities();
    assert!(caps.levels.contains(&level));
    let locks = caps.ops.contains(&MopKind::RLock);
    let mut s = target.connect(EndpointKind::Primary).await.unwrap();
    assert_eq!(s.endpoint(), EndpointKind::Primary);
    for tbl in 0..u16::try_from(tables.len()).unwrap() {
        table_suite(&mut s, tbl, level, locks).await;
    }
    let bad = s
        .execute(&[r(u16::try_from(tables.len()).unwrap(), 1)], level)
        .await;
    assert!(
        matches!(bad, TxnOutcome::Fail { ref error } if error.starts_with("bad-request")),
        "{bad:?}"
    );
    if !locks {
        let l = s
            .execute(
                &[Mop::R {
                    tbl: 0,
                    id: 1,
                    lock: true,
                    out: None,
                }],
                level,
            )
            .await;
        assert!(
            matches!(l, TxnOutcome::Fail { ref error } if error.starts_with("unsupported")),
            "{l:?}"
        );
    }
    let unsupported = [
        Isolation::ReadUncommitted,
        Isolation::ReadCommitted,
        Isolation::RepeatableRead,
        Isolation::Snapshot,
        Isolation::Serializable,
    ]
    .into_iter()
    .find(|l| !caps.levels.contains(l));
    if let Some(l) = unsupported {
        let o = s.execute(&[r(0, 1)], l).await;
        assert!(
            matches!(o, TxnOutcome::Fail { ref error } if error.starts_with("unsupported")),
            "{o:?}"
        );
    }
    assert!(
        target.connect(EndpointKind::Replica).await.is_err()
            || caps.endpoints.contains(&EndpointKind::Replica)
    );
    target.teardown(tables).await.unwrap();
}
