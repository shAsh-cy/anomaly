//! A small builder for hand-written histories on one table (`t`, index 0),
//! used by the pinned tests, the generators and the soundness documents.

use anomaly_history::io::History;
use anomaly_history::{AggFn, Family, Header, Mop, Op, OpType, Pred, PredRow};

/// Builds a history one operation at a time. Each operation gets the next
/// index and the next time (time and index advance together).
#[derive(Debug, Clone)]
pub struct HistoryBuilder {
    header: Header,
    ops: Vec<Op>,
}

impl HistoryBuilder {
    /// A builder for one table named `t`.
    pub fn new(family: Family) -> Self {
        HistoryBuilder {
            header: Header {
                v: anomaly_history::HISTORY_VERSION,
                workload: family,
                tables: vec!["t".into()],
                indexed: vec![],
                target: "synthetic".into(),
                seed: 0,
                profile: None,
            },
            ops: Vec::new(),
        }
    }

    fn push(&mut self, process: u32, session: u32, kind: OpType, txn: Vec<Mop>) -> &mut Self {
        let index = self.ops.len() as u64;
        self.ops.push(Op {
            index,
            process,
            session,
            kind,
            time: index,
            txn,
            endpoint: None,
            error: None,
        });
        self
    }

    /// Append an invoke; results are stripped.
    pub fn invoke(&mut self, process: u32, session: u32, mops: &[Mop]) -> &mut Self {
        let txn = mops.iter().map(strip_results).collect();
        self.push(process, session, OpType::Invoke, txn)
    }

    /// Append a completion (`ok`, `fail` or `info`).
    pub fn complete(
        &mut self,
        process: u32,
        session: u32,
        kind: OpType,
        mops: Vec<Mop>,
    ) -> &mut Self {
        self.push(process, session, kind, mops)
    }

    /// Append a whole transaction (invoke then completion) on a process
    /// whose session number equals the process number.
    pub fn txn(&mut self, process: u32, kind: OpType, mops: Vec<Mop>) -> &mut Self {
        self.invoke(process, process, &mops);
        self.complete(process, process, kind, mops)
    }

    /// Invoke every transaction, then complete them in the same order, so
    /// that no real-time order holds among them. Process `i` runs entry `i`
    /// after `first_process`.
    pub fn concurrent(&mut self, first_process: u32, txns: Vec<(OpType, Vec<Mop>)>) -> &mut Self {
        for (p, (_, mops)) in (first_process..).zip(&txns) {
            self.invoke(p, p, mops);
        }
        for (p, (kind, mops)) in (first_process..).zip(txns) {
            self.complete(p, p, kind, mops);
        }
        self
    }

    /// The history built so far.
    pub fn build(&self) -> History {
        History {
            header: self.header.clone(),
            ops: self.ops.clone(),
        }
    }
}

/// The micro-operation with its result cleared, as on an invoke line.
pub fn strip_results(m: &Mop) -> Mop {
    let mut m = m.clone();
    match &mut m {
        Mop::R { out, .. } | Mop::Ups { out, .. } => *out = None,
        Mop::Pr { out, .. } => *out = None,
        Mop::Agg { out, .. } => *out = None,
        Mop::Ap { .. } | Mop::Mv { .. } | Mop::Ins { .. } | Mop::Del { .. } => {}
    }
    m
}

/// `r(t, id)` returning `trace`.
pub fn r(id: u64, trace: &[u64]) -> Mop {
    Mop::R {
        tbl: 0,
        id,
        lock: false,
        out: Some(trace.to_vec()),
    }
}

/// `r(t, id)` with an unknown result.
pub fn r_unknown(id: u64) -> Mop {
    Mop::R {
        tbl: 0,
        id,
        lock: false,
        out: None,
    }
}

/// `ap(t, id, tok)`.
pub fn ap(id: u64, tok: u64) -> Mop {
    Mop::Ap { tbl: 0, id, tok }
}

/// `mv(t, id, tok, attr)`.
pub fn mv(id: u64, tok: u64, attr: i64) -> Mop {
    Mop::Mv {
        tbl: 0,
        id,
        tok,
        attr,
    }
}

/// `ins(t, id, tok, attr)` with `wbit` and `grp` 0.
pub fn ins(id: u64, tok: u64, attr: i64, wbit: u32) -> Mop {
    Mop::Ins {
        tbl: 0,
        id,
        tok,
        attr,
        wbit,
        grp: 0,
    }
}

/// `del(t, id, tok)`.
pub fn del(id: u64, tok: u64) -> Mop {
    Mop::Del { tbl: 0, id, tok }
}

/// `ups(t, id, tok, attr)` with `grp` 0 and the recorded trace after.
pub fn ups(id: u64, tok: u64, attr: i64, wbit: u32, out: Option<&[u64]>) -> Mop {
    Mop::Ups {
        tbl: 0,
        id,
        tok,
        attr,
        wbit,
        grp: 0,
        out: out.map(<[u64]>::to_vec),
    }
}

/// `pr(t, P)` returning rows `(id, trace, attr)`.
pub fn pr(pred: Pred, rows: &[(u64, &[u64], i64)]) -> Mop {
    Mop::Pr {
        tbl: 0,
        pred,
        lock: false,
        out: Some(
            rows.iter()
                .map(|&(id, trace, attr)| PredRow {
                    id,
                    trace: trace.to_vec(),
                    attr,
                })
                .collect(),
        ),
    }
}

/// `agg(t, P, func)` returning `value`; `grp = 0` when `pred` has no
/// group (format 2 restricts every aggregate to one group).
pub fn agg(pred: Pred, func: AggFn, value: &str) -> Mop {
    Mop::Agg {
        tbl: 0,
        pred: Pred {
            grp: pred.grp.or(Some(0)),
            ..pred
        },
        func,
        out: Some(value.into()),
    }
}

/// `attr >= a`.
pub fn ge(a: i64) -> Pred {
    Pred {
        lo: Some(a),
        hi: None,
        grp: None,
    }
}

/// `attr <= b`.
pub fn le(b: i64) -> Pred {
    Pred {
        lo: None,
        hi: Some(b),
        grp: None,
    }
}

/// `attr BETWEEN a AND b`.
pub fn between(a: i64, b: i64) -> Pred {
    Pred {
        lo: Some(a),
        hi: Some(b),
        grp: None,
    }
}
