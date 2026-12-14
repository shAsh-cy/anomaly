//! SQLite adapter (rusqlite, bundled) in WAL mode. Several connections
//! share one database file; blocking calls run on `spawn_blocking`.
//! SQLite is serializable only and has no `FOR UPDATE`.

use crate::common::Schema;
use crate::driver::{ErrClass, ExecError, SqlExec, drive};
use crate::sql::{Dialect, Stmt, StmtOut, Val};
use anomaly_history::Mop;
use anomaly_target::{
    BoxFuture, Budget, Capabilities, EndpointKind, Isolation, MopKind, SENTINEL_TABLE, Session,
    Target, TargetError, TxnOutcome,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, ffi};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Operations of the SQLite family: everything but locking reads.
pub fn sqlite_family_ops() -> Vec<MopKind> {
    vec![
        MopKind::R,
        MopKind::Ap,
        MopKind::Mv,
        MopKind::Ins,
        MopKind::Del,
        MopKind::Pr,
        MopKind::Agg,
        MopKind::Ups,
    ]
}

/// A local SQLite database file.
pub struct SqliteTarget {
    path: PathBuf,
    schema: Arc<Schema>,
    caps: Capabilities,
}

fn open(path: &Path) -> Result<Connection, TargetError> {
    let c = Connection::open(path).map_err(|e| TargetError::Connection(e.to_string()))?;
    c.busy_timeout(Duration::from_secs(5))
        .and_then(|()| c.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(())))
        .map_err(|e| TargetError::Connection(e.to_string()))?;
    Ok(c)
}

fn classify(e: &rusqlite::Error) -> ExecError {
    let class = match e {
        rusqlite::Error::SqliteFailure(f, _) => match f.code {
            ErrorCode::ConstraintViolation
                if f.extended_code.get() == ffi::SQLITE_CONSTRAINT_PRIMARYKEY
                    || f.extended_code.get() == ffi::SQLITE_CONSTRAINT_UNIQUE =>
            {
                ErrClass::UniqueViolation
            }
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => ErrClass::Busy,
            ErrorCode::SystemIoFailure
            | ErrorCode::DatabaseCorrupt
            | ErrorCode::DiskFull
            | ErrorCode::OutOfMemory => ErrClass::Lost,
            _ => ErrClass::Other,
        },
        _ => ErrClass::Other,
    };
    ExecError::new(class, &e.to_string())
}

/// Run one statement on a rusqlite connection.
pub(crate) fn run_stmt(conn: &Connection, stmt: &Stmt) -> Result<StmtOut, ExecError> {
    let mut st = conn.prepare(&stmt.sql).map_err(|e| classify(&e))?;
    for (i, a) in stmt.args.iter().enumerate() {
        let r = match a {
            Val::Int(v) => st.raw_bind_parameter(i + 1, v),
            Val::Text(s) => st.raw_bind_parameter(i + 1, s.as_str()),
            Val::Null => st.raw_bind_parameter(i + 1, rusqlite::types::Null),
        };
        r.map_err(|e| classify(&e))?;
    }
    let cols = st.column_count();
    if cols == 0 {
        let affected = st.raw_execute().map_err(|e| classify(&e))?;
        return Ok(StmtOut {
            rows: Vec::new(),
            affected: affected as u64,
        });
    }
    let mut rows = st.raw_query();
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|e| classify(&e))? {
        let mut vals = Vec::with_capacity(cols);
        for i in 0..cols {
            let v = row.get_ref(i).map_err(|e| classify(&e))?;
            vals.push(match v {
                ValueRef::Integer(x) => Val::Int(x),
                ValueRef::Text(t) => Val::Text(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Null => Val::Null,
                ValueRef::Real(_) | ValueRef::Blob(_) => {
                    return Err(ExecError::new(ErrClass::Other, "unexpected column type"));
                }
            });
        }
        out.push(vals);
    }
    let affected = out.len() as u64;
    Ok(StmtOut {
        rows: out,
        affected,
    })
}

struct RsExec<'a>(&'a mut Connection);

impl SqlExec for RsExec<'_> {
    fn run(&mut self, stmt: &Stmt) -> impl Future<Output = Result<StmtOut, ExecError>> + Send {
        std::future::ready(run_stmt(self.0, stmt))
    }
}

/// `BEGIN` for the SQLite family: writers take the write lock up front so
/// that a lock upgrade cannot fail half way.
pub(crate) fn begin_for(txn: &[Mop]) -> &'static str {
    if txn.iter().any(|m| m.written_token().is_some()) {
        "BEGIN IMMEDIATE"
    } else {
        "BEGIN DEFERRED"
    }
}

impl SqliteTarget {
    /// A target on the database file at `path`.
    pub fn new(path: &Path, schema: Schema) -> Self {
        SqliteTarget {
            path: path.to_path_buf(),
            schema: Arc::new(schema),
            caps: Capabilities {
                ops: sqlite_family_ops(),
                levels: vec![Isolation::Serializable],
                endpoints: vec![EndpointKind::Primary],
                interactive: true,
                hosted: false,
            },
        }
    }

    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, TargetError> + Send + 'static,
    ) -> Result<T, TargetError> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || f(&open(&path)?))
            .await
            .map_err(|e| TargetError::Connection(e.to_string()))?
    }
}

fn ddl(c: &Connection, sql: &str) -> Result<(), TargetError> {
    c.execute_batch(sql)
        .map_err(|e| TargetError::Connection(e.to_string()))
}

impl Target for SqliteTarget {
    fn name(&self) -> &'static str {
        "sqlite"
    }

    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn budget(&self) -> Option<&Budget> {
        None
    }

    fn init<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            Schema::check_names(tables)?;
            let mut stmts: Vec<String> = tables
                .iter()
                .flat_map(|t| Dialect::Sqlite.create_table(t, self.schema.is_indexed(t)))
                .collect();
            stmts.push(Dialect::Sqlite.create_sentinel());
            self.blocking(move |c| stmts.iter().try_for_each(|s| ddl(c, s)))
                .await
        })
    }

    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        Box::pin(self.blocking(|c| {
            c.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [SENTINEL_TABLE],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)
            .map_err(|e| TargetError::Connection(e.to_string()))
        }))
    }

    fn connect(
        &self,
        endpoint: EndpointKind,
    ) -> BoxFuture<'_, Result<Box<dyn Session>, TargetError>> {
        Box::pin(async move {
            if endpoint != EndpointKind::Primary {
                return Err(TargetError::Unsupported(format!("endpoint {endpoint:?}")));
            }
            let path = self.path.clone();
            let conn = tokio::task::spawn_blocking(move || open(&path))
                .await
                .map_err(|e| TargetError::Connection(e.to_string()))??;
            Ok(Box::new(SqliteSession {
                conn: Some(conn),
                path: self.path.clone(),
                schema: Arc::clone(&self.schema),
            }) as Box<dyn Session>)
        })
    }

    fn teardown<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            Schema::check_names(tables)?;
            let stmts: Vec<String> = tables
                .iter()
                .map(|t| Dialect::Sqlite.drop_table(t))
                .collect();
            self.blocking(move |c| stmts.iter().try_for_each(|s| ddl(c, s)))
                .await
        })
    }
}

/// One connection to the database file.
pub struct SqliteSession {
    conn: Option<Connection>,
    path: PathBuf,
    schema: Arc<Schema>,
}

impl SqliteSession {
    async fn run_txn(&mut self, txn: &[Mop], level: Isolation) -> TxnOutcome {
        if level != Isolation::Serializable {
            return TxnOutcome::Fail {
                error: format!("unsupported: isolation level {level:?}"),
            };
        }
        let conn = self.conn.take();
        let path = self.path.clone();
        let schema = Arc::clone(&self.schema);
        let txn = txn.to_vec();
        let job = tokio::task::spawn_blocking(move || {
            let mut conn = match conn {
                Some(c) => c,
                None => match open(&path) {
                    Ok(c) => c,
                    Err(e) => {
                        return (
                            None,
                            TxnOutcome::Fail {
                                error: e.to_string(),
                            },
                        );
                    }
                },
            };
            let rt = tokio::runtime::Handle::current();
            let out = rt.block_on(drive(
                &mut RsExec(&mut conn),
                Dialect::Sqlite,
                &schema,
                &txn,
                begin_for(&txn),
            ));
            if !conn.is_autocommit() {
                // A lost statement can leave a transaction open.
                let _ = conn.execute_batch("ROLLBACK");
            }
            (Some(conn), out)
        });
        match job.await {
            Ok((conn, out)) => {
                self.conn = conn;
                out
            }
            Err(e) => TxnOutcome::Info {
                error: format!("engine task failed: {e}"),
                partial: Vec::new(),
            },
        }
    }
}

impl Session for SqliteSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(self.run_txn(txn, level))
    }

    fn endpoint(&self) -> EndpointKind {
        EndpointKind::Primary
    }
}
