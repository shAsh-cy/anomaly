//! libSQL remote (Turso Cloud) over the Hrana HTTP pipeline protocol
//! (`POST /v2/pipeline`). A transaction is one Hrana stream: every
//! statement is a request carrying the stream's baton, so the transaction
//! is interactive like the other SQL adapters.

use crate::common::{Schema, check_http_url};
use crate::driver::{ErrClass, ExecError, SqlExec, drive};
use crate::sql::{Dialect, Stmt, StmtOut, Val};
use crate::sqlite::{begin_for, sqlite_family_ops};
use anomaly_history::Mop;
use anomaly_target::{
    BoxFuture, Budget, Capabilities, EndpointKind, Isolation, SENTINEL_TABLE, Session, Target,
    TargetError, TxnOutcome,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::sync::Arc;
use std::time::Duration;

struct Inner {
    pipeline: String,
    token: String,
    client: reqwest::Client,
}

/// A libSQL server reached over Hrana HTTP.
pub struct LibsqlTarget {
    inner: Arc<Inner>,
    schema: Arc<Schema>,
    caps: Capabilities,
    budget: Option<Budget>,
}

impl std::fmt::Debug for LibsqlTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LibsqlTarget { .. }")
    }
}

#[derive(Deserialize)]
struct PipelineResp {
    baton: Option<String>,
    results: Vec<Json>,
}

#[derive(Serialize)]
struct PipelineReq<'a> {
    baton: Option<&'a str>,
    requests: Vec<Json>,
}

fn encode(v: &Val) -> Json {
    match v {
        Val::Null => json!({"type": "null"}),
        Val::Int(i) => json!({"type": "integer", "value": i.to_string()}),
        Val::Text(s) => json!({"type": "text", "value": s}),
    }
}

fn decode(v: &Json) -> Result<Val, ExecError> {
    let bad = || ExecError::new(ErrClass::Other, "unexpected value from server");
    match v.get("type").and_then(Json::as_str) {
        Some("null") => Ok(Val::Null),
        Some("integer") => v
            .get("value")
            .and_then(Json::as_str)
            .and_then(|s| s.parse().ok())
            .map(Val::Int)
            .ok_or_else(bad),
        Some("text") => v
            .get("value")
            .and_then(Json::as_str)
            .map(|s| Val::Text(s.to_string()))
            .ok_or_else(bad),
        _ => Err(bad()),
    }
}

fn execute_req(stmt: &Stmt) -> Json {
    json!({
        "type": "execute",
        "stmt": {"sql": stmt.sql, "args": stmt.args.iter().map(encode).collect::<Vec<_>>(), "want_rows": true}
    })
}

fn classify(err: &Json) -> ExecError {
    let msg = err.get("message").and_then(Json::as_str).unwrap_or("error");
    let code = err.get("code").and_then(Json::as_str).unwrap_or("");
    let class = if code.starts_with("SQLITE_CONSTRAINT_PRIMARYKEY")
        || code.starts_with("SQLITE_CONSTRAINT_UNIQUE")
        || msg.contains("UNIQUE constraint failed")
    {
        ErrClass::UniqueViolation
    } else if code.starts_with("SQLITE_BUSY") || code.starts_with("SQLITE_LOCKED") {
        ErrClass::Busy
    } else {
        ErrClass::Other
    };
    ExecError::new(class, msg)
}

fn stmt_out(result: &Json) -> Result<StmtOut, ExecError> {
    if result.get("type").and_then(Json::as_str) == Some("error") {
        return Err(classify(result.get("error").unwrap_or(&Json::Null)));
    }
    let r = result
        .pointer("/response/result")
        .ok_or_else(|| ExecError::new(ErrClass::Lost, "malformed pipeline result"))?;
    let mut rows = Vec::new();
    for row in r.get("rows").and_then(Json::as_array).into_iter().flatten() {
        let cells = row.as_array().map_or(&[][..], Vec::as_slice);
        rows.push(cells.iter().map(decode).collect::<Result<Vec<_>, _>>()?);
    }
    let affected = r
        .get("affected_row_count")
        .and_then(Json::as_u64)
        .unwrap_or(0);
    Ok(StmtOut { rows, affected })
}

impl Inner {
    async fn pipeline(
        &self,
        baton: Option<&str>,
        requests: Vec<Json>,
    ) -> Result<PipelineResp, ExecError> {
        let lost = |m: String| ExecError::new(ErrClass::Lost, &m);
        let resp = self
            .client
            .post(&self.pipeline)
            .bearer_auth(&self.token)
            .json(&PipelineReq { baton, requests })
            .send()
            .await
            .map_err(|e| lost(e.without_url().to_string()))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(lost(format!("http {}", status.as_u16())));
        }
        resp.json::<PipelineResp>()
            .await
            .map_err(|e| lost(e.without_url().to_string()))
    }

    /// Run statements on a fresh stream and close it.
    async fn oneshot(&self, stmts: &[Stmt]) -> Result<Vec<StmtOut>, TargetError> {
        let mut reqs: Vec<Json> = stmts.iter().map(execute_req).collect();
        reqs.push(json!({"type": "close"}));
        let resp = self
            .pipeline(None, reqs)
            .await
            .map_err(|e| TargetError::Connection(e.msg))?;
        resp.results
            .iter()
            .take(stmts.len())
            .map(|r| stmt_out(r).map_err(|e| TargetError::Connection(e.msg)))
            .collect()
    }
}

struct HranaExec<'a> {
    inner: &'a Inner,
    baton: Option<String>,
}

impl SqlExec for HranaExec<'_> {
    async fn run(&mut self, stmt: &Stmt) -> Result<StmtOut, ExecError> {
        let mut reqs = vec![execute_req(stmt)];
        let closing = stmt.sql == "COMMIT" || stmt.sql == "ROLLBACK";
        if closing {
            reqs.push(json!({"type": "close"}));
        }
        let resp = self.inner.pipeline(self.baton.as_deref(), reqs).await?;
        self.baton = if closing { None } else { resp.baton };
        let first = resp
            .results
            .first()
            .ok_or_else(|| ExecError::new(ErrClass::Lost, "empty pipeline response"))?;
        stmt_out(first)
    }
}

impl LibsqlTarget {
    /// A target at `url` (`libsql://`, `https://`, or `http://` on this
    /// machine) authenticated with `token`.
    pub fn new(
        url: &str,
        token: &str,
        schema: Schema,
        budget: Option<Budget>,
    ) -> Result<Self, TargetError> {
        let hosted = check_http_url(url)?;
        if hosted && budget.is_none() {
            return Err(TargetError::BudgetExhausted(
                "a hosted libSQL target needs a budget".into(),
            ));
        }
        let base = url
            .strip_prefix("libsql://")
            .map_or_else(|| url.to_string(), |h| format!("https://{h}"));
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .https_only(hosted)
            .build()
            .map_err(|e| TargetError::Connection(e.without_url().to_string()))?;
        Ok(LibsqlTarget {
            inner: Arc::new(Inner {
                pipeline: format!("{}/v2/pipeline", base.trim_end_matches('/')),
                token: token.to_string(),
                client,
            }),
            schema: Arc::new(schema),
            caps: Capabilities {
                ops: sqlite_family_ops(),
                levels: vec![Isolation::Serializable],
                endpoints: vec![EndpointKind::Primary],
                interactive: true,
                hosted,
            },
            budget: if hosted { budget } else { None },
        })
    }
}

impl Target for LibsqlTarget {
    fn name(&self) -> &'static str {
        "libsql"
    }

    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn budget(&self) -> Option<&Budget> {
        self.budget.as_ref()
    }

    fn init<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            Schema::check_names(tables)?;
            let mut stmts: Vec<Stmt> = tables
                .iter()
                .flat_map(|t| Dialect::Sqlite.create_table(t, self.schema.is_indexed(t)))
                .map(|s| Stmt::plain(&s))
                .collect();
            stmts.push(Stmt::plain(&Dialect::Sqlite.create_sentinel()));
            self.inner.oneshot(&stmts).await.map(drop)
        })
    }

    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        Box::pin(async move {
            let q = Stmt {
                sql: "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1".into(),
                args: vec![Val::Text(SENTINEL_TABLE.into())],
            };
            let out = self.inner.oneshot(&[q]).await?;
            Ok(
                matches!(out.first().and_then(|o| o.rows.first()).and_then(|r| r.first()), Some(Val::Int(n)) if *n > 0),
            )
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
            Ok(Box::new(LibsqlSession {
                inner: Arc::clone(&self.inner),
                schema: Arc::clone(&self.schema),
            }) as Box<dyn Session>)
        })
    }

    fn teardown<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            Schema::check_names(tables)?;
            let stmts: Vec<Stmt> = tables
                .iter()
                .map(|t| Stmt::plain(&Dialect::Sqlite.drop_table(t)))
                .collect();
            self.inner.oneshot(&stmts).await.map(drop)
        })
    }
}

/// A session; each transaction opens its own Hrana stream.
pub struct LibsqlSession {
    inner: Arc<Inner>,
    schema: Arc<Schema>,
}

impl LibsqlSession {
    async fn run_txn(&mut self, txn: &[Mop], level: Isolation) -> TxnOutcome {
        if level != Isolation::Serializable {
            return TxnOutcome::Fail {
                error: format!("unsupported: isolation level {level:?}"),
            };
        }
        let mut ex = HranaExec {
            inner: &self.inner,
            baton: None,
        };
        let out = drive(&mut ex, Dialect::Sqlite, &self.schema, txn, begin_for(txn)).await;
        if let Some(b) = ex.baton.take() {
            // Close a stream left open by an error; the server rolls back.
            let _ = self
                .inner
                .pipeline(Some(&b), vec![json!({"type": "close"})])
                .await;
        }
        out
    }
}

impl Session for LibsqlSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(self.run_txn(txn, level))
    }

    fn endpoint(&self) -> EndpointKind {
        EndpointKind::Primary
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_errors() {
        for v in [Val::Null, Val::Int(-3), Val::Text("1,2".into())] {
            assert_eq!(decode(&encode(&v)).unwrap(), v);
        }
        assert!(decode(&json!({"type": "float", "value": 1.0})).is_err());
        assert!(decode(&json!({"type": "integer", "value": "x"})).is_err());
        let e = classify(
            &json!({"message": "UNIQUE constraint failed: t.id", "code": "SQLITE_CONSTRAINT"}),
        );
        assert_eq!(e.class, ErrClass::UniqueViolation);
        assert_eq!(
            classify(&json!({"message": "locked", "code": "SQLITE_BUSY"})).class,
            ErrClass::Busy
        );
        assert_eq!(classify(&json!({})).class, ErrClass::Other);
        assert!(stmt_out(&json!({"type": "ok"})).is_err());
        assert!(stmt_out(&json!({"type": "error", "error": {"message": "x"}})).is_err());
        let ok = stmt_out(
            &json!({"type": "ok", "response": {"type": "execute", "result": {
            "cols": [], "rows": [[{"type": "integer", "value": "4"}]], "affected_row_count": 1}}}),
        )
        .unwrap();
        assert_eq!(ok.rows, vec![vec![Val::Int(4)]]);
        assert_eq!(ok.affected, 1);
        assert!(
            LibsqlTarget::new(
                "http://db.example",
                "t",
                Schema::new(&["anomaly_t".into()], &[]).unwrap(),
                None
            )
            .is_err()
        );
        assert!(matches!(
            LibsqlTarget::new(
                "libsql://db.example",
                "t",
                Schema::new(&["anomaly_t".into()], &[]).unwrap(),
                None
            ),
            Err(TargetError::BudgetExhausted(_))
        ));
        let t = LibsqlTarget::new(
            "libsql://db.example",
            "t",
            Schema::new(&["anomaly_t".into()], &[]).unwrap(),
            Some(crate::budgets::turso_cloud()),
        )
        .unwrap();
        assert_eq!(t.inner.pipeline, "https://db.example/v2/pipeline");
        assert!(t.capabilities().hosted);
        assert_eq!(format!("{t:?}"), "LibsqlTarget { .. }");
    }
}
