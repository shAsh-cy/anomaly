//! Small fixed programs for exhaustive exploration: 3 transactions of 3
//! micro-operations each, 2 rows per table, `attr` in {0, 1, 2}.

use anomaly_history::{AggFn, Family, HISTORY_VERSION, Header, Mop, Pred};

/// Header with one plain table (0) and one indexed table (1).
pub fn header() -> Header {
    Header {
        v: HISTORY_VERSION,
        workload: Family::A,
        tables: vec!["t0".into(), "t0_ix".into()],
        indexed: vec!["t0_ix".into()],
        target: "unset".into(),
        seed: 0,
        profile: None,
    }
}

pub fn ins(tbl: u16, id: u64, tok: u64, attr: i64) -> Mop {
    Mop::Ins {
        tbl,
        id,
        tok,
        attr,
        wbit: u32::try_from(id).unwrap_or(u32::MAX),
        grp: 0,
    }
}
pub fn ap(tbl: u16, id: u64, tok: u64) -> Mop {
    Mop::Ap { tbl, id, tok }
}
pub fn mv(tbl: u16, id: u64, tok: u64, attr: i64) -> Mop {
    Mop::Mv { tbl, id, tok, attr }
}
pub fn del(tbl: u16, id: u64, tok: u64) -> Mop {
    Mop::Del { tbl, id, tok }
}
pub fn r(tbl: u16, id: u64) -> Mop {
    Mop::R {
        tbl,
        id,
        lock: false,
        out: None,
    }
}
pub fn rl(tbl: u16, id: u64) -> Mop {
    Mop::R {
        tbl,
        id,
        lock: true,
        out: None,
    }
}
pub fn ge(a: i64) -> Pred {
    Pred {
        lo: Some(a),
        hi: None,
        grp: None,
    }
}
pub fn le(b: i64) -> Pred {
    Pred {
        lo: None,
        hi: Some(b),
        grp: None,
    }
}
pub fn pr(tbl: u16, pred: Pred) -> Mop {
    Mop::Pr {
        tbl,
        pred,
        lock: false,
        out: None,
    }
}
pub fn sum(tbl: u16, pred: Pred) -> Mop {
    Mop::Agg {
        tbl,
        pred,
        func: AggFn::Sum,
        out: None,
    }
}
pub fn ups(tbl: u16, id: u64, tok: u64, attr: i64) -> Mop {
    Mop::Ups {
        tbl,
        id,
        tok,
        attr,
        wbit: u32::try_from(id).unwrap_or(u32::MAX),
        grp: 0,
        out: None,
    }
}

/// Named programs, one transaction list per client slot.
pub fn programs() -> Vec<(&'static str, Vec<Vec<Vec<Mop>>>)> {
    vec![
        (
            "item write skew",
            vec![
                vec![vec![ins(0, 1, 1, 0), ins(0, 2, 2, 0), ap(0, 1, 3)]],
                vec![vec![r(0, 1), r(0, 2), ap(0, 2, 4)]],
                vec![vec![r(0, 2), r(0, 1), ap(0, 1, 5)]],
            ],
        ),
        (
            "predicate growth on indexed table",
            vec![
                vec![vec![ins(1, 1, 1, 0), ins(1, 2, 2, 1), ap(1, 1, 3)]],
                vec![vec![pr(1, ge(1)), mv(1, 1, 4, 2), r(1, 2)]],
                vec![vec![r(1, 1), ap(1, 2, 5), sum(1, ge(1))]],
            ],
        ),
        (
            "predicate shrink on plain table",
            vec![
                vec![vec![ins(0, 1, 1, 0), ins(0, 2, 2, 1), mv(0, 2, 3, 2)]],
                vec![vec![pr(0, le(1)), del(0, 1, 4), ap(0, 2, 5)]],
                vec![vec![sum(0, le(1)), ap(0, 1, 6), pr(0, le(1))]],
            ],
        ),
        (
            "concurrent inserts and readers",
            vec![
                vec![vec![ins(1, 1, 1, 0), r(1, 2), pr(1, ge(0))]],
                vec![vec![ins(1, 2, 2, 2), r(1, 1), sum(1, ge(1))]],
                vec![vec![r(1, 1), r(1, 2), pr(1, ge(1))]],
            ],
        ),
        (
            "upserts and locking reads",
            vec![
                vec![vec![ins(1, 1, 1, 0), rl(1, 2), ap(1, 1, 2)]],
                vec![vec![ups(1, 2, 3, 1), rl(1, 1), ap(1, 1, 4)]],
                vec![vec![ups(1, 2, 5, 1), r(1, 1), pr(1, ge(0))]],
            ],
        ),
    ]
}
