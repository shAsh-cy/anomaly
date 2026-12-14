//! Turso's open-source engine (the `turso` crate, 0.8.4) on a local file,
//! in its default mode or in MVCC mode with `BEGIN CONCURRENT`. The
//! [`child`] module runs the same engine in a subprocess that can be
//! killed with SIGKILL.

pub mod child;
pub mod proto;

use crate::common::Schema;
use crate::driver::{ErrClass, ExecError, SqlExec, drive};
use crate::sql::{Dialect, Stmt, StmtOut, Val};
use crate::sqlite::{begin_for, sqlite_family_ops};
use anomaly_history::Mop;
use anomaly_target::{
    BoxFuture, Budget, Capabilities, EndpointKind, Isolation, SENTINEL_TABLE, Session, Target,
    TargetError, TxnOutcome,
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use turso::{Builder, Connection, Database, Value};

/// Journal mode of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TursoMode {
    /// WAL, one writer at a time: serializable.
    Default,
    /// Multi-version concurrency control: `BEGIN CONCURRENT` gives
    /// snapshot isolation with commit-time write-conflict checks.
    Mvcc,
}

impl TursoMode {
    /// Isolation levels the mode supports.
    pub fn levels(self) -> Vec<Isolation> {
        match self {
            TursoMode::Default => vec![Isolation::Serializable],
            TursoMode::Mvcc => vec![Isolation::Snapshot],
        }
    }

    fn begin(self, level: Isolation, txn: &[Mop]) -> Option<&'static str> {
        match (self, level) {
            (TursoMode::Default, Isolation::Serializable) => Some(begin_for(txn)),
            (TursoMode::Mvcc, Isolation::Snapshot) => Some("BEGIN CONCURRENT"),
            _ => None,
        }
    }
}

/// Capabilities of a Turso target in `mode`.
pub fn capabilities(mode: TursoMode) -> Capabilities {
    Capabilities {
        ops: sqlite_family_ops(),
        levels: mode.levels(),
        endpoints: vec![EndpointKind::Primary],
        interactive: true,
        hosted: false,
    }
}

/// An in-process Turso database.
pub struct TursoTarget {
    db: Database,
    mode: TursoMode,
    schema: Arc<Schema>,
    caps: Capabilities,
}

fn conn_err(e: &turso::Error) -> TargetError {
    TargetError::Connection(e.to_string())
}

fn classify(e: &turso::Error) -> ExecError {
    let text = e.to_string();
    let class = match e {
        turso::Error::Constraint(m) if m.contains("UNIQUE") || m.contains("PRIMARY KEY") => {
            ErrClass::UniqueViolation
        }
        turso::Error::Busy(_) | turso::Error::BusySnapshot(_) => ErrClass::Busy,
        turso::Error::Error(m) if m.to_ascii_lowercase().contains("conflict") => {
            ErrClass::Serialization
        }
        turso::Error::IoError(..) | turso::Error::Corrupt(_) | turso::Error::DatabaseFull(_) => {
            ErrClass::Lost
        }
        _ => ErrClass::Other,
    };
    ExecError::new(class, &text)
}

fn to_value(v: &Val) -> Value {
    match v {
        Val::Null => Value::Null,
        Val::Int(i) => Value::Integer(*i),
        Val::Text(s) => Value::Text(s.clone()),
    }
}

async fn run_stmt(conn: &Connection, stmt: &Stmt) -> Result<StmtOut, ExecError> {
    let mut st = conn.prepare(&stmt.sql).await.map_err(|e| classify(&e))?;
    let args: Vec<Value> = stmt.args.iter().map(to_value).collect();
    let cols = st.column_count();
    if cols == 0 {
        let affected = st.execute(args).await.map_err(|e| classify(&e))?;
        return Ok(StmtOut {
            rows: Vec::new(),
            affected,
        });
    }
    let mut rows = st.query(args).await.map_err(|e| classify(&e))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().await.map_err(|e| classify(&e))? {
        let mut vals = Vec::with_capacity(cols);
        for i in 0..cols {
            vals.push(match row.get_value(i).map_err(|e| classify(&e))? {
                Value::Null => Val::Null,
                Value::Integer(x) => Val::Int(x),
                Value::Text(s) => Val::Text(s),
                Value::Real(_) | Value::Blob(_) => {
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

struct TursoExec<'a>(&'a Connection);

impl SqlExec for TursoExec<'_> {
    fn run(&mut self, stmt: &Stmt) -> impl Future<Output = Result<StmtOut, ExecError>> + Send {
        run_stmt(self.0, stmt)
    }
}

impl TursoTarget {
    /// Open (or create) the database at `path` in `mode`.
    pub async fn open(path: &Path, mode: TursoMode, schema: Schema) -> Result<Self, TargetError> {
        let p = path
            .to_str()
            .ok_or_else(|| TargetError::Connection("database path is not UTF-8".into()))?;
        let db = Builder::new_local(p)
            .build()
            .await
            .map_err(|e| conn_err(&e))?;
        if mode == TursoMode::Mvcc {
            let c = db.connect().map_err(|e| conn_err(&e))?;
            c.pragma_update("journal_mode", "'mvcc'")
                .await
                .map_err(|e| conn_err(&e))?;
        }
        Ok(TursoTarget {
            db,
            mode,
            schema: Arc::new(schema),
            caps: capabilities(mode),
        })
    }

    fn conn(&self) -> Result<Connection, TargetError> {
        let c = self.db.connect().map_err(|e| conn_err(&e))?;
        c.busy_timeout(Duration::from_secs(5))
            .map_err(|e| conn_err(&e))?;
        Ok(c)
    }

    async fn ddl(&self, stmts: &[String]) -> Result<(), TargetError> {
        let c = self.conn()?;
        for s in stmts {
            c.execute(s, ()).await.map_err(|e| conn_err(&e))?;
        }
        Ok(())
    }

    /// A session for the child-process server, without boxing.
    pub(crate) fn session(&self) -> Result<TursoSession, TargetError> {
        Ok(TursoSession {
            conn: self.conn()?,
            mode: self.mode,
            schema: Arc::clone(&self.schema),
        })
    }
}

impl Target for TursoTarget {
    fn name(&self) -> &str {
        match self.mode {
            TursoMode::Default => "turso",
            TursoMode::Mvcc => "turso-mvcc",
        }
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
            self.ddl(&stmts).await
        })
    }

    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        Box::pin(async move {
            let c = self.conn()?;
            let mut rows = c
                .query(
                    "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = ?1",
                    [SENTINEL_TABLE],
                )
                .await
                .map_err(|e| conn_err(&e))?;
            let row = rows.next().await.map_err(|e| conn_err(&e))?;
            Ok(row
                .and_then(|r| r.get::<i64>(0).ok())
                .is_some_and(|n| n > 0))
        })
    }

    fn connect(
        &self,
        endpoint: EndpointKind,
    ) -> BoxFuture<'_, Result<Box<dyn Session>, TargetError>> {
        Box::pin(async move {
            if endpoint != EndpointKind::Primary {
                return Err(TargetError::Unsupported(format!("endpoint {endpoint:?}")));
            }
            Ok(Box::new(self.session()?) as Box<dyn Session>)
        })
    }

    fn teardown<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            Schema::check_names(tables)?;
            let stmts: Vec<String> = tables
                .iter()
                .map(|t| Dialect::Sqlite.drop_table(t))
                .collect();
            self.ddl(&stmts).await
        })
    }
}

/// One Turso connection.
pub struct TursoSession {
    conn: Connection,
    mode: TursoMode,
    schema: Arc<Schema>,
}

impl TursoSession {
    pub(crate) async fn run_txn(&mut self, txn: &[Mop], level: Isolation) -> TxnOutcome {
        let Some(begin) = self.mode.begin(level, txn) else {
            return TxnOutcome::Fail {
                error: format!("unsupported: isolation level {level:?}"),
            };
        };
        let out = drive(
            &mut TursoExec(&self.conn),
            Dialect::Sqlite,
            &self.schema,
            txn,
            begin,
        )
        .await;
        if !self.conn.is_autocommit().unwrap_or(true) {
            // A lost statement can leave a transaction open.
            let _ = self.conn.execute("ROLLBACK", ()).await;
        }
        out
    }
}

impl Session for TursoSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(self.run_txn(txn, level))
    }

    fn endpoint(&self) -> EndpointKind {
        EndpointKind::Primary
    }
}
