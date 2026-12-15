//! Fixed, parameterised SQL for every micro-operation, shared by the SQL
//! adapters. Table names come only from a validated [`Schema`]; values are
//! always bound as parameters.

use crate::common::{Schema, format_trace, weight as weight_of};
use anomaly_history::{AggFn, Mop, Pred};

/// SQL dialect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// PostgreSQL: `$n` parameters, `BIGINT` weights summed by the
    /// database, `FOR UPDATE`.
    Postgres,
    /// SQLite family (SQLite, Turso, libSQL): `?n` parameters, `BIGINT`
    /// weights summed exactly by the client from one statement's rows (so
    /// a sum past `2^63` is recorded, not an overflow error), no
    /// `FOR UPDATE`.
    Sqlite,
}

/// A bound value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Val {
    /// SQL NULL.
    Null,
    /// 64-bit integer.
    Int(i64),
    /// Text.
    Text(String),
}

/// One statement with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    /// SQL text.
    pub sql: String,
    /// Positional arguments.
    pub args: Vec<Val>,
}

impl Stmt {
    /// A statement without arguments.
    pub fn plain(sql: &str) -> Self {
        Stmt {
            sql: sql.to_string(),
            args: Vec::new(),
        }
    }
}

/// Result of one statement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StmtOut {
    /// Rows returned.
    pub rows: Vec<Vec<Val>>,
    /// Rows affected, for writes.
    pub affected: u64,
}

/// What a micro-operation expects back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// `r`: zero or one row with a trace.
    Trace,
    /// `ap`, `mv`, `del`: exactly one row affected.
    OneRow,
    /// `ins`: nothing.
    Nothing,
    /// `pr`: rows `(id, trace, attr)`.
    PredRows,
    /// `agg` computed by the database: one decimal value.
    Scalar,
    /// `agg` sum computed from the `w` of the matching rows.
    WeightRows,
    /// `ups`: one row holding the new trace.
    Returning,
}

/// Errors from planning a micro-operation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// Table index out of range.
    #[error("bad-request: table index {0} out of range")]
    Table(u16),
    /// A value that does not fit the column type.
    #[error("bad-request: {0}")]
    Value(&'static str),
    /// Not supported by the dialect.
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
}

fn int(v: u64, what: &'static str) -> Result<Val, PlanError> {
    i64::try_from(v)
        .map(Val::Int)
        .map_err(|_| PlanError::Value(what))
}

fn weight(wbit: u32) -> Result<Val, PlanError> {
    weight_of(wbit)
        .map(Val::Int)
        .ok_or(PlanError::Value("wbit above MAX_WBIT"))
}

impl Dialect {
    fn p(self, n: usize) -> String {
        match self {
            Dialect::Postgres => format!("${n}"),
            Dialect::Sqlite => format!("?{n}"),
        }
    }

    /// `CREATE TABLE` statements for one workload table.
    pub fn create_table(self, name: &str, indexed: bool) -> Vec<String> {
        let mut v = vec![format!(
            "CREATE TABLE IF NOT EXISTS {name} (id BIGINT PRIMARY KEY, trace TEXT NOT NULL, \
             attr BIGINT NOT NULL, w BIGINT NOT NULL, grp SMALLINT NOT NULL)"
        )];
        if indexed {
            v.push(format!(
                "CREATE INDEX IF NOT EXISTS {name}_attr ON {name} (attr)"
            ));
        }
        v
    }

    /// Statement creating the sentinel table.
    pub fn create_sentinel(self) -> String {
        format!(
            "CREATE TABLE IF NOT EXISTS {} (note TEXT NOT NULL)",
            anomaly_target::SENTINEL_TABLE
        )
    }

    /// Statement dropping one workload table.
    pub fn drop_table(self, name: &str) -> String {
        format!("DROP TABLE IF EXISTS {name}")
    }

    fn where_clause(self, pred: &Pred, args: &mut Vec<Val>) -> String {
        let mut parts = Vec::new();
        if let Some(lo) = pred.lo {
            args.push(Val::Int(lo));
            parts.push(format!("attr >= {}", self.p(args.len())));
        }
        if let Some(hi) = pred.hi {
            args.push(Val::Int(hi));
            parts.push(format!("attr <= {}", self.p(args.len())));
        }
        if let Some(g) = pred.grp {
            args.push(Val::Int(i64::from(g)));
            parts.push(format!("grp = {}", self.p(args.len())));
        }
        if parts.is_empty() {
            "TRUE".to_string()
        } else {
            parts.join(" AND ")
        }
    }

    fn lock(self, lock: bool) -> Result<&'static str, PlanError> {
        match (self, lock) {
            (_, false) => Ok(""),
            (Dialect::Postgres, true) => Ok(" FOR UPDATE"),
            (Dialect::Sqlite, true) => Err(PlanError::Unsupported("FOR UPDATE")),
        }
    }

    fn insert_values(self) -> String {
        let cast = |n: usize, ty: &str| match self {
            Dialect::Postgres => format!("${n}::{ty}"),
            Dialect::Sqlite => format!("?{n}"),
        };
        format!(
            "VALUES ({}, {}, {}, {}, {})",
            self.p(1),
            self.p(2),
            self.p(3),
            cast(4, "bigint"),
            cast(5, "smallint")
        )
    }

    /// Plan one micro-operation.
    pub fn plan(self, schema: &Schema, m: &Mop) -> Result<(Stmt, Expect), PlanError> {
        let t = schema.table(m.tbl()).ok_or(PlanError::Table(m.tbl()))?;
        let (p1, p2, p3) = (self.p(1), self.p(2), self.p(3));
        let (sql, args, expect) = match m {
            Mop::R { id, lock, .. } => (
                format!("SELECT trace FROM {t} WHERE id = {p1}{}", self.lock(*lock)?),
                vec![int(*id, "id")?],
                Expect::Trace,
            ),
            Mop::Ap { id, tok, .. } => (
                format!("UPDATE {t} SET trace = trace || ',' || {p2} WHERE id = {p1}"),
                vec![int(*id, "id")?, Val::Text(tok.to_string())],
                Expect::OneRow,
            ),
            Mop::Mv { id, tok, attr, .. } => (
                format!("UPDATE {t} SET trace = trace || ',' || {p2}, attr = {p3} WHERE id = {p1}"),
                vec![int(*id, "id")?, Val::Text(tok.to_string()), Val::Int(*attr)],
                Expect::OneRow,
            ),
            Mop::Ins {
                id,
                tok,
                attr,
                wbit,
                grp,
                ..
            } => (
                format!(
                    "INSERT INTO {t} (id, trace, attr, w, grp) {}",
                    self.insert_values()
                ),
                Self::row_args(*id, *tok, *attr, *wbit, *grp)?,
                Expect::Nothing,
            ),
            Mop::Del { id, .. } => (
                format!("DELETE FROM {t} WHERE id = {p1}"),
                vec![int(*id, "id")?],
                Expect::OneRow,
            ),
            Mop::Pr { pred, lock, .. } => {
                let mut args = Vec::new();
                let w = self.where_clause(pred, &mut args);
                let l = self.lock(*lock)?;
                (
                    format!("SELECT id, trace, attr FROM {t} WHERE {w} ORDER BY id{l}"),
                    args,
                    Expect::PredRows,
                )
            }
            Mop::Agg { pred, func, .. } => self.plan_agg(t, pred, *func)?,
            Mop::Ups {
                id,
                tok,
                attr,
                wbit,
                grp,
                ..
            } => (
                format!(
                    "INSERT INTO {t} AS x (id, trace, attr, w, grp) {} ON CONFLICT (id) DO UPDATE \
                     SET trace = x.trace || ',' || excluded.trace RETURNING trace",
                    self.insert_values()
                ),
                Self::row_args(*id, *tok, *attr, *wbit, *grp)?,
                Expect::Returning,
            ),
        };
        Ok((Stmt { sql, args }, expect))
    }

    fn row_args(id: u64, tok: u64, attr: i64, wbit: u32, grp: i16) -> Result<Vec<Val>, PlanError> {
        Ok(vec![
            int(id, "id")?,
            Val::Text(format_trace(&[tok])),
            Val::Int(attr),
            weight(wbit)?,
            Val::Int(i64::from(grp)),
        ])
    }

    /// An aggregate always carries `grp = g` (ADR 0013); one without is
    /// refused rather than summed over the whole table.
    fn plan_agg(
        self,
        t: &str,
        pred: &Pred,
        func: AggFn,
    ) -> Result<(String, Vec<Val>, Expect), PlanError> {
        if pred.grp.is_none() {
            return Err(PlanError::Value("aggregate without grp"));
        }
        let mut args = Vec::new();
        let w = self.where_clause(pred, &mut args);
        Ok(match (self, func) {
            (Dialect::Postgres, AggFn::Count) => (
                format!("SELECT COUNT(*)::text FROM {t} WHERE {w}"),
                args,
                Expect::Scalar,
            ),
            (Dialect::Postgres, AggFn::Sum) => (
                format!("SELECT COALESCE(SUM(w), 0)::text FROM {t} WHERE {w}"),
                args,
                Expect::Scalar,
            ),
            (Dialect::Sqlite, AggFn::Count) => (
                format!("SELECT COUNT(*) FROM {t} WHERE {w}"),
                args,
                Expect::Scalar,
            ),
            (Dialect::Sqlite, AggFn::Sum) => (
                format!("SELECT w FROM {t} WHERE {w}"),
                args,
                Expect::WeightRows,
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::MAX_WBIT;

    fn schema() -> Schema {
        Schema::new(&["anomaly_t".into()], &[]).unwrap()
    }

    #[test]
    fn plans_postgres() {
        let s = schema();
        let d = Dialect::Postgres;
        let (st, e) = d
            .plan(
                &s,
                &Mop::R {
                    tbl: 0,
                    id: 3,
                    lock: true,
                    out: None,
                },
            )
            .unwrap();
        assert_eq!(
            st.sql,
            "SELECT trace FROM anomaly_t WHERE id = $1 FOR UPDATE"
        );
        assert_eq!(e, Expect::Trace);
        let pred = Pred {
            lo: Some(1),
            hi: Some(5),
            grp: Some(2),
        };
        let (st, _) = d
            .plan(
                &s,
                &Mop::Pr {
                    tbl: 0,
                    pred,
                    lock: false,
                    out: None,
                },
            )
            .unwrap();
        assert_eq!(
            st.sql,
            "SELECT id, trace, attr FROM anomaly_t WHERE attr >= $1 AND attr <= $2 AND grp = $3 ORDER BY id"
        );
        assert_eq!(st.args, vec![Val::Int(1), Val::Int(5), Val::Int(2)]);
        let (st, e) = d
            .plan(
                &s,
                &Mop::Agg {
                    tbl: 0,
                    pred: Pred {
                        lo: None,
                        hi: None,
                        grp: Some(4),
                    },
                    func: AggFn::Sum,
                    out: None,
                },
            )
            .unwrap();
        assert_eq!(
            st.sql,
            "SELECT COALESCE(SUM(w), 0)::text FROM anomaly_t WHERE grp = $1"
        );
        assert_eq!(e, Expect::Scalar);
        let no_grp = Mop::Agg {
            tbl: 0,
            pred: Pred {
                lo: Some(0),
                hi: None,
                grp: None,
            },
            func: AggFn::Sum,
            out: None,
        };
        assert_eq!(
            d.plan(&s, &no_grp),
            Err(PlanError::Value("aggregate without grp"))
        );
        assert!(Dialect::Sqlite.plan(&s, &no_grp).is_err());
        let (st, _) = d
            .plan(
                &s,
                &Mop::Ins {
                    tbl: 0,
                    id: 1,
                    tok: 9,
                    attr: 0,
                    wbit: 62,
                    grp: 1,
                },
            )
            .unwrap();
        assert_eq!(st.args[3], Val::Int(1 << 62));
        assert!(st.sql.contains("$4::bigint"));
    }

    #[test]
    #[allow(clippy::too_many_lines)] // one table of cases
    fn plans_sqlite_and_errors() {
        let s = schema();
        let d = Dialect::Sqlite;
        assert_eq!(
            d.plan(
                &s,
                &Mop::R {
                    tbl: 0,
                    id: 3,
                    lock: true,
                    out: None
                }
            ),
            Err(PlanError::Unsupported("FOR UPDATE"))
        );
        assert_eq!(
            d.plan(
                &s,
                &Mop::R {
                    tbl: 1,
                    id: 3,
                    lock: false,
                    out: None
                }
            ),
            Err(PlanError::Table(1))
        );
        assert!(matches!(
            d.plan(
                &s,
                &Mop::Ap {
                    tbl: 0,
                    id: u64::MAX,
                    tok: 1
                }
            ),
            Err(PlanError::Value(_))
        ));
        assert!(matches!(
            d.plan(
                &s,
                &Mop::Ins {
                    tbl: 0,
                    id: 1,
                    tok: 1,
                    attr: 0,
                    wbit: MAX_WBIT + 1,
                    grp: 0
                }
            ),
            Err(PlanError::Value(_))
        ));
        let (st, e) = d
            .plan(
                &s,
                &Mop::Agg {
                    tbl: 0,
                    pred: Pred {
                        lo: Some(0),
                        hi: None,
                        grp: Some(0),
                    },
                    func: AggFn::Sum,
                    out: None,
                },
            )
            .unwrap();
        assert_eq!(
            st.sql,
            "SELECT w FROM anomaly_t WHERE attr >= ?1 AND grp = ?2"
        );
        assert_eq!(e, Expect::WeightRows);
        let (st, _) = d
            .plan(
                &s,
                &Mop::Ups {
                    tbl: 0,
                    id: 1,
                    tok: 4,
                    attr: 0,
                    wbit: 0,
                    grp: 0,
                    out: None,
                },
            )
            .unwrap();
        assert!(st.sql.contains("ON CONFLICT (id) DO UPDATE"));
        assert_eq!(d.create_table("anomaly_t", true).len(), 2);
        assert!(Dialect::Postgres.create_table("anomaly_t", false)[0].contains("w BIGINT"));
        assert!(d.create_table("anomaly_t", false)[0].contains("w BIGINT"));
        assert!(d.create_sentinel().contains("anomaly_sentinel"));
        assert_eq!(d.drop_table("anomaly_t"), "DROP TABLE IF EXISTS anomaly_t");
        assert_eq!(Stmt::plain("COMMIT").args, vec![]);
        for m in [
            Mop::Mv {
                tbl: 0,
                id: 1,
                tok: 2,
                attr: 3,
            },
            Mop::Del {
                tbl: 0,
                id: 1,
                tok: 2,
            },
            Mop::Agg {
                tbl: 0,
                pred: Pred {
                    lo: None,
                    hi: None,
                    grp: Some(0),
                },
                func: AggFn::Count,
                out: None,
            },
        ] {
            assert!(d.plan(&s, &m).is_ok());
            assert!(Dialect::Postgres.plan(&s, &m).is_ok());
        }
        assert!(
            Dialect::Postgres
                .plan(
                    &s,
                    &Mop::Agg {
                        tbl: 0,
                        pred: Pred {
                            lo: None,
                            hi: Some(1),
                            grp: Some(0)
                        },
                        func: AggFn::Count,
                        out: None
                    }
                )
                .unwrap()
                .0
                .sql
                .contains("COUNT(*)::text")
        );
    }
}
