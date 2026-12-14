//! One transaction driver for every interactive SQL adapter: plan all
//! statements, `BEGIN`, run each micro-operation, `COMMIT`, and classify
//! the outcome as `ok`, `fail` (definitely not committed) or `info`.

use crate::common::{Schema, parse_trace, redact, sum_decimals};
use crate::sql::{Dialect, Expect, Stmt, StmtOut, Val};
use anomaly_history::{Mop, PredRow};
use anomaly_target::TxnOutcome;
use std::future::Future;

/// Error classes that decide `fail` or `info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrClass {
    /// Primary-key violation.
    UniqueViolation,
    /// Serialization failure or write conflict.
    Serialization,
    /// Deadlock detected.
    Deadlock,
    /// Lock not available (SQLite `BUSY`).
    Busy,
    /// The database answered with another error.
    Other,
    /// The connection or engine is gone, or the outcome of the statement
    /// is unknown.
    Lost,
}

/// A statement error, already free of credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecError {
    /// Class.
    pub class: ErrClass,
    /// Short text for the history.
    pub msg: String,
}

impl ExecError {
    /// Build an error, redacting credentials from `msg`.
    pub fn new(class: ErrClass, msg: &str) -> Self {
        ExecError {
            class,
            msg: redact(msg),
        }
    }

    fn label(&self) -> String {
        match self.class {
            ErrClass::UniqueViolation => "unique-violation".into(),
            ErrClass::Serialization => format!("serialization-failure: {}", self.msg),
            ErrClass::Deadlock => format!("deadlock: {}", self.msg),
            ErrClass::Busy => format!("busy: {}", self.msg),
            ErrClass::Other => self.msg.clone(),
            ErrClass::Lost => format!("connection: {}", self.msg),
        }
    }

    /// Whether an error answered to `COMMIT` proves the transaction did
    /// not commit. Only conflict classes do; anything else may have
    /// committed (for example a backend terminated after its commit
    /// record was flushed), so it is `info`.
    fn commit_is_definite(&self) -> bool {
        matches!(
            self.class,
            ErrClass::Serialization
                | ErrClass::Deadlock
                | ErrClass::Busy
                | ErrClass::UniqueViolation
        )
    }
}

/// Something that runs one statement.
pub trait SqlExec: Send {
    /// Run a statement.
    fn run(&mut self, stmt: &Stmt) -> impl Future<Output = Result<StmtOut, ExecError>> + Send;
}

fn text_of(v: &Val) -> Option<String> {
    match v {
        Val::Text(s) => Some(s.clone()),
        Val::Int(i) => Some(i.to_string()),
        Val::Null => None,
    }
}

fn bad(msg: &str) -> ExecError {
    ExecError::new(ErrClass::Other, &format!("unexpected result: {msg}"))
}

fn first_text(out: &StmtOut) -> Result<String, ExecError> {
    out.rows
        .first()
        .and_then(|r| r.first())
        .and_then(text_of)
        .ok_or_else(|| bad("missing value"))
}

/// Fill a micro-operation's result from its statement output.
pub fn apply(m: &Mop, expect: Expect, out: &StmtOut) -> Result<Mop, ExecError> {
    let mut m = m.clone();
    match (&mut m, expect) {
        (Mop::R { out: o, .. }, Expect::Trace) => {
            *o = Some(match out.rows.len() {
                0 => Vec::new(),
                1 => parse_trace(&first_text(out)?).map_err(|e| bad(&e))?,
                _ => return Err(bad("more than one row for a key")),
            });
        }
        (_, Expect::OneRow) => {
            if out.affected != 1 {
                return Err(ExecError::new(ErrClass::Other, "row-missing"));
            }
        }
        (Mop::Pr { out: o, .. }, Expect::PredRows) => {
            let mut rows = Vec::with_capacity(out.rows.len());
            for r in &out.rows {
                rows.push(pred_row(r)?);
            }
            *o = Some(rows);
        }
        (Mop::Agg { out: o, .. }, Expect::Scalar) => {
            let v = first_text(out)?;
            *o = Some(sum_decimals([v.as_str()]).map_err(|e| bad(&e))?);
        }
        (Mop::Agg { out: o, .. }, Expect::WeightRows) => {
            let parts: Vec<String> = out
                .rows
                .iter()
                .filter_map(|r| r.first().and_then(text_of))
                .collect();
            if parts.len() != out.rows.len() {
                return Err(bad("null weight"));
            }
            *o = Some(sum_decimals(parts.iter().map(String::as_str)).map_err(|e| bad(&e))?);
        }
        (Mop::Ups { out: o, .. }, Expect::Returning) => {
            *o = Some(parse_trace(&first_text(out)?).map_err(|e| bad(&e))?);
        }
        (_, Expect::Nothing) => {}
        _ => return Err(bad("plan and operation disagree")),
    }
    Ok(m)
}

fn pred_row(r: &[Val]) -> Result<PredRow, ExecError> {
    match r {
        [Val::Int(id), trace, Val::Int(attr)] => Ok(PredRow {
            id: u64::try_from(*id).map_err(|_| bad("negative id"))?,
            trace: parse_trace(&text_of(trace).ok_or_else(|| bad("null trace"))?)
                .map_err(|e| bad(&e))?,
            attr: *attr,
        }),
        _ => Err(bad("predicate row shape")),
    }
}

/// Plan, run and classify one transaction.
pub async fn drive<E: SqlExec>(
    exec: &mut E,
    dialect: Dialect,
    schema: &Schema,
    txn: &[Mop],
    begin: &str,
) -> TxnOutcome {
    let mut plans = Vec::with_capacity(txn.len());
    for m in txn {
        match dialect.plan(schema, m) {
            Ok(p) => plans.push(p),
            Err(e) => {
                return TxnOutcome::Fail {
                    error: e.to_string(),
                };
            }
        }
    }
    if let Err(e) = exec.run(&Stmt::plain(begin)).await {
        return fail_and_rollback(exec, &e).await;
    }
    let mut done = Vec::with_capacity(txn.len());
    for (m, (stmt, expect)) in txn.iter().zip(&plans) {
        let res = exec.run(stmt).await.and_then(|out| apply(m, *expect, &out));
        match res {
            Ok(filled) => done.push(filled),
            // No COMMIT was sent, so the transaction did not commit.
            Err(e) => return fail_and_rollback(exec, &e).await,
        }
    }
    match exec.run(&Stmt::plain("COMMIT")).await {
        Ok(_) => TxnOutcome::Ok(done),
        Err(e) if e.commit_is_definite() => fail_and_rollback(exec, &e).await,
        Err(e) => TxnOutcome::Info {
            error: e.label(),
            partial: done,
        },
    }
}

async fn fail_and_rollback<E: SqlExec>(exec: &mut E, e: &ExecError) -> TxnOutcome {
    if e.class != ErrClass::Lost {
        // Best effort; a failure here leaves the session to reconnect.
        let _ = exec.run(&Stmt::plain("ROLLBACK")).await;
    }
    TxnOutcome::Fail { error: e.label() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::{AggFn, Pred};
    use std::collections::VecDeque;

    /// Replays scripted results and records statements.
    struct Script {
        results: VecDeque<Result<StmtOut, ExecError>>,
        seen: Vec<String>,
    }

    impl SqlExec for Script {
        fn run(&mut self, stmt: &Stmt) -> impl Future<Output = Result<StmtOut, ExecError>> + Send {
            self.seen.push(stmt.sql.clone());
            let r = self.results.pop_front().unwrap_or(Ok(StmtOut::default()));
            std::future::ready(r)
        }
    }

    #[allow(clippy::unnecessary_wraps)] // scripted results are Results
    fn rows(v: Vec<Vec<Val>>) -> Result<StmtOut, ExecError> {
        Ok(StmtOut {
            rows: v,
            affected: 0,
        })
    }

    fn run(results: Vec<Result<StmtOut, ExecError>>, txn: &[Mop]) -> (TxnOutcome, Vec<String>) {
        let schema = Schema::new(&["anomaly_t".into()], &[]).unwrap();
        let mut s = Script {
            results: results.into(),
            seen: vec![],
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let o = rt.block_on(drive(&mut s, Dialect::Sqlite, &schema, txn, "BEGIN"));
        (o, s.seen)
    }

    fn lost() -> ExecError {
        ExecError::new(ErrClass::Lost, "reset")
    }

    #[test]
    fn ok_path_fills_results() {
        let p = Pred {
            lo: Some(0),
            hi: None,
            grp: None,
        };
        let txn = [
            Mop::R {
                tbl: 0,
                id: 1,
                lock: false,
                out: None,
            },
            Mop::Pr {
                tbl: 0,
                pred: p,
                lock: false,
                out: None,
            },
            Mop::Agg {
                tbl: 0,
                pred: p,
                func: AggFn::Sum,
                out: None,
            },
            Mop::Agg {
                tbl: 0,
                pred: p,
                func: AggFn::Count,
                out: None,
            },
            Mop::Ups {
                tbl: 0,
                id: 1,
                tok: 3,
                attr: 0,
                wbit: 0,
                grp: 0,
                out: None,
            },
            Mop::Ap {
                tbl: 0,
                id: 1,
                tok: 4,
            },
        ];
        let (o, seen) = run(
            vec![
                Ok(StmtOut::default()),
                rows(vec![vec![Val::Text("1,2".into())]]),
                rows(vec![vec![
                    Val::Int(1),
                    Val::Text("1,2".into()),
                    Val::Int(5),
                ]]),
                rows(vec![
                    vec![Val::Text("2".into())],
                    vec![Val::Text("4".into())],
                ]),
                rows(vec![vec![Val::Int(2)]]),
                rows(vec![vec![Val::Text("1,2,3".into())]]),
                Ok(StmtOut {
                    rows: vec![],
                    affected: 1,
                }),
            ],
            &txn,
        );
        let TxnOutcome::Ok(done) = o else {
            panic!("{o:?}")
        };
        assert_eq!(
            done[0],
            Mop::R {
                tbl: 0,
                id: 1,
                lock: false,
                out: Some(vec![1, 2])
            }
        );
        assert!(matches!(&done[1], Mop::Pr { out: Some(r), .. } if r[0].attr == 5));
        assert!(matches!(&done[2], Mop::Agg { out: Some(s), .. } if s == "6"));
        assert!(matches!(&done[3], Mop::Agg { out: Some(s), .. } if s == "2"));
        assert!(matches!(&done[4], Mop::Ups { out: Some(t), .. } if t == &vec![1, 2, 3]));
        assert_eq!(seen.first().unwrap(), "BEGIN");
        assert_eq!(seen.last().unwrap(), "COMMIT");
    }

    #[test]
    fn failures_and_info() {
        let ap = [Mop::Ap {
            tbl: 0,
            id: 1,
            tok: 4,
        }];
        let (o, seen) = run(vec![Ok(StmtOut::default()), Ok(StmtOut::default())], &ap);
        assert_eq!(
            o,
            TxnOutcome::Fail {
                error: "row-missing".into()
            }
        );
        assert_eq!(seen.last().unwrap(), "ROLLBACK");
        let ins = [Mop::Ins {
            tbl: 0,
            id: 1,
            tok: 1,
            attr: 0,
            wbit: 0,
            grp: 0,
        }];
        let (o, _) = run(
            vec![
                Ok(StmtOut::default()),
                Err(ExecError::new(ErrClass::UniqueViolation, "dup")),
            ],
            &ins,
        );
        assert_eq!(
            o,
            TxnOutcome::Fail {
                error: "unique-violation".into()
            }
        );
        let (o, seen) = run(vec![Ok(StmtOut::default()), Err(lost())], &ins);
        assert!(matches!(o, TxnOutcome::Fail { .. }));
        assert_ne!(seen.last().unwrap(), "ROLLBACK");
        let (o, _) = run(
            vec![Ok(StmtOut::default()), Ok(StmtOut::default()), Err(lost())],
            &ins,
        );
        assert!(matches!(o, TxnOutcome::Info { ref partial, .. } if partial.len() == 1));
        let (o, _) = run(
            vec![
                Ok(StmtOut::default()),
                Ok(StmtOut::default()),
                Err(ExecError::new(ErrClass::Other, "57P01")),
            ],
            &ins,
        );
        assert!(matches!(o, TxnOutcome::Info { .. }));
        let (o, _) = run(
            vec![
                Ok(StmtOut::default()),
                Ok(StmtOut::default()),
                Err(ExecError::new(ErrClass::Serialization, "40001")),
            ],
            &ins,
        );
        assert!(
            matches!(o, TxnOutcome::Fail { ref error } if error.starts_with("serialization-failure"))
        );
        let (o, _) = run(vec![Err(ExecError::new(ErrClass::Busy, "locked"))], &ins);
        assert!(matches!(o, TxnOutcome::Fail { ref error } if error.starts_with("busy")));
        let (o, seen) = run(
            vec![],
            &[Mop::R {
                tbl: 9,
                id: 1,
                lock: false,
                out: None,
            }],
        );
        assert!(matches!(o, TxnOutcome::Fail { ref error } if error.starts_with("bad-request")));
        assert_eq!(seen, Vec::<String>::new());
    }

    #[test]
    fn apply_rejects_bad_results() {
        let r = Mop::R {
            tbl: 0,
            id: 1,
            lock: false,
            out: None,
        };
        let two = StmtOut {
            rows: vec![vec![Val::Text("1".into())], vec![Val::Text("1".into())]],
            affected: 0,
        };
        assert!(apply(&r, Expect::Trace, &two).is_err());
        let badtrace = StmtOut {
            rows: vec![vec![Val::Text("x".into())]],
            affected: 0,
        };
        assert!(apply(&r, Expect::Trace, &badtrace).is_err());
        let p = Mop::Pr {
            tbl: 0,
            pred: Pred {
                lo: None,
                hi: None,
                grp: None,
            },
            lock: false,
            out: None,
        };
        let shape = StmtOut {
            rows: vec![vec![Val::Int(1)]],
            affected: 0,
        };
        assert!(apply(&p, Expect::PredRows, &shape).is_err());
        let neg = StmtOut {
            rows: vec![vec![Val::Int(-1), Val::Text(String::new()), Val::Int(0)]],
            affected: 0,
        };
        assert!(apply(&p, Expect::PredRows, &neg).is_err());
        let a = Mop::Agg {
            tbl: 0,
            pred: Pred {
                lo: None,
                hi: None,
                grp: None,
            },
            func: AggFn::Sum,
            out: None,
        };
        let nul = StmtOut {
            rows: vec![vec![Val::Null]],
            affected: 0,
        };
        assert!(apply(&a, Expect::WeightRows, &nul).is_err());
        assert!(apply(&a, Expect::Scalar, &nul).is_err());
        assert!(apply(&r, Expect::Returning, &badtrace).is_err());
        assert!(apply(&r, Expect::Nothing, &StmtOut::default()).is_ok());
        let e = ExecError::new(ErrClass::Deadlock, "x");
        assert!(e.label().starts_with("deadlock"));
        assert_eq!(
            ExecError::new(ErrClass::Other, "password=pw").msg,
            "password=***"
        );
    }
}
