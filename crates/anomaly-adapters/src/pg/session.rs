//! A PostgreSQL session: one connection to one endpoint, reopened lazily
//! after the server closes it.

use super::{Endpoint, begin_sql, connect};
use crate::common::{Schema, redact};
use crate::driver::{ErrClass, ExecError, SqlExec, drive};
use crate::sql::{Dialect, Stmt, StmtOut, Val};
use anomaly_history::Mop;
use anomaly_target::{BoxFuture, EndpointKind, Isolation, Session, TargetError, TxnOutcome};
use std::future::Future;
use std::sync::Arc;
use tokio_postgres::error::SqlState;
use tokio_postgres::types::{ToSql, Type};
use tokio_postgres::{Client, Row};

/// A session on one endpoint.
pub struct PgSession {
    client: Option<Client>,
    endpoint: Arc<Endpoint>,
    schema: Arc<Schema>,
}

/// Driver error text without credentials: the SQLSTATE and server message
/// for database errors, the driver's description otherwise.
pub(crate) fn describe(e: &tokio_postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => format!("{}: {}", db.code().code(), db.message()),
        None => redact(&e.to_string()),
    }
}

fn classify(e: &tokio_postgres::Error) -> ExecError {
    let class = match e.code() {
        Some(c) if *c == SqlState::UNIQUE_VIOLATION => ErrClass::UniqueViolation,
        Some(c) if *c == SqlState::T_R_SERIALIZATION_FAILURE => ErrClass::Serialization,
        Some(c) if *c == SqlState::T_R_DEADLOCK_DETECTED => ErrClass::Deadlock,
        Some(_) => ErrClass::Other,
        None => ErrClass::Lost,
    };
    ExecError::new(class, &describe(e))
}

struct PgExec<'a>(&'a Client);

fn returns_rows(sql: &str) -> bool {
    sql.starts_with("SELECT") || sql.contains(" RETURNING ")
}

fn decode(row: &Row) -> Result<Vec<Val>, ExecError> {
    let mut out = Vec::with_capacity(row.len());
    for (i, col) in row.columns().iter().enumerate() {
        let v = match *col.type_() {
            Type::INT8 => row
                .try_get::<_, Option<i64>>(i)
                .map(|v| v.map_or(Val::Null, Val::Int)),
            Type::INT2 => row
                .try_get::<_, Option<i16>>(i)
                .map(|v| v.map_or(Val::Null, |x| Val::Int(i64::from(x)))),
            Type::TEXT => row
                .try_get::<_, Option<String>>(i)
                .map(|v| v.map_or(Val::Null, Val::Text)),
            _ => return Err(ExecError::new(ErrClass::Other, "unexpected column type")),
        };
        out.push(v.map_err(|e| ExecError::new(ErrClass::Other, &e.to_string()))?);
    }
    Ok(out)
}

impl SqlExec for PgExec<'_> {
    fn run(&mut self, stmt: &Stmt) -> impl Future<Output = Result<StmtOut, ExecError>> + Send {
        let client = self.0;
        let sql = stmt.sql.clone();
        let args = stmt.args.clone();
        async move {
            let null: Option<i64> = None;
            let params: Vec<(&(dyn ToSql + Sync), Type)> = args
                .iter()
                .map(|a| match a {
                    Val::Int(i) => (i as &(dyn ToSql + Sync), Type::INT8),
                    Val::Text(s) => (s as &(dyn ToSql + Sync), Type::TEXT),
                    Val::Null => (&null as &(dyn ToSql + Sync), Type::INT8),
                })
                .collect();
            if returns_rows(&sql) {
                let rows = client
                    .query_typed(&sql, &params)
                    .await
                    .map_err(|e| classify(&e))?;
                let rows = rows.iter().map(decode).collect::<Result<Vec<_>, _>>()?;
                let affected = rows.len() as u64;
                Ok(StmtOut { rows, affected })
            } else {
                let affected = client
                    .execute_typed(&sql, &params)
                    .await
                    .map_err(|e| classify(&e))?;
                Ok(StmtOut {
                    rows: Vec::new(),
                    affected,
                })
            }
        }
    }
}

impl PgSession {
    pub(crate) async fn open(
        endpoint: Arc<Endpoint>,
        schema: Arc<Schema>,
    ) -> Result<Self, TargetError> {
        let client = connect(&endpoint).await?;
        Ok(PgSession {
            client: Some(client),
            endpoint,
            schema,
        })
    }

    async fn run_txn(&mut self, txn: &[Mop], level: Isolation) -> TxnOutcome {
        let Some(begin) = begin_sql(level) else {
            return TxnOutcome::Fail {
                error: format!("unsupported: isolation level {level:?}"),
            };
        };
        if self.client.as_ref().is_none_or(Client::is_closed) {
            self.client = None;
            match connect(&self.endpoint).await {
                Ok(c) => self.client = Some(c),
                // Nothing was sent, so nothing committed.
                Err(e) => {
                    return TxnOutcome::Fail {
                        error: e.to_string(),
                    };
                }
            }
        }
        let Some(client) = self.client.as_ref() else {
            return TxnOutcome::Fail {
                error: "connection: not connected".into(),
            };
        };
        let mut ex = PgExec(client);
        drive(&mut ex, Dialect::Postgres, &self.schema, txn, begin).await
    }
}

impl Session for PgSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(self.run_txn(txn, level))
    }

    fn endpoint(&self) -> EndpointKind {
        self.endpoint.kind
    }
}

#[cfg(test)]
mod tests {
    use super::returns_rows;

    #[test]
    fn row_returning_statements() {
        assert!(returns_rows("SELECT 1"));
        assert!(returns_rows(
            "INSERT INTO t AS x VALUES (1) ON CONFLICT (id) DO UPDATE SET a = 1 RETURNING trace"
        ));
        assert!(!returns_rows("UPDATE t SET trace = trace WHERE id = $1"));
        assert!(!returns_rows("BEGIN ISOLATION LEVEL SERIALIZABLE"));
    }
}
