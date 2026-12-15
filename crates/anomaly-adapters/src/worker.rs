//! Client side of the Worker HTTP contract (`docs/schema/worker-contract.md`):
//! one `POST /v1/txn` per transaction, bearer secret, D1 bookmarks kept per
//! session. TLS is required for any host but this machine.

use crate::common::Schema;
use crate::http::{BodyError, HttpEndpoint, MAX_RESPONSE_BYTES, read_capped};
use anomaly_history::Mop;
use anomaly_target::{
    BoxFuture, Budget, Capabilities, EndpointKind, Isolation, SENTINEL_TABLE, Session, Target,
    TargetError, TxnOutcome,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Error code of a 429 refused by the Worker's daily quota: no retry
/// will succeed before the next UTC day.
pub const QUOTA_EXHAUSTED: &str = "quota-exhausted";

/// Largest weight exponent the Worker accepts (ADR 0013).
pub const MAX_WORKER_WBIT: u32 = anomaly_history::MAX_WBIT;

/// Storage backend behind the Worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// Cloudflare D1, one batch per transaction.
    D1,
    /// A Durable Object, `transactionSync` per transaction.
    Do,
}

#[derive(Serialize)]
struct TxnRequest<'a> {
    backend: Backend,
    tables: &'a [String],
    txn: Vec<Mop>,
    bookmark: Option<&'a str>,
    level: &'static str,
}

/// Response body of `POST /v1/txn`.
#[derive(Debug, Deserialize)]
struct TxnResponse {
    status: String,
    #[serde(default)]
    txn: Vec<Mop>,
    error: Option<String>,
    bookmark: Option<String>,
}

struct Inner {
    endpoint: reqwest::Url,
    secret: String,
    backend: Backend,
    tables: Vec<String>,
    client: reqwest::Client,
}

/// A Worker endpoint.
pub struct WorkerTarget {
    inner: Arc<Inner>,
    caps: Capabilities,
    budget: Option<Budget>,
}

impl std::fmt::Debug for WorkerTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL may identify the owner's account and the secret is
        // sensitive; neither is printed.
        f.debug_struct("WorkerTarget")
            .field("backend", &self.inner.backend)
            .finish_non_exhaustive()
    }
}

/// Clear out every `out` field, as the contract requires on requests.
fn strip_results(txn: &[Mop]) -> Vec<Mop> {
    txn.iter()
        .cloned()
        .map(|mut m| {
            match &mut m {
                Mop::R { out, .. } | Mop::Ups { out, .. } => *out = None,
                Mop::Pr { out, .. } => *out = None,
                Mop::Agg { out, .. } => *out = None,
                Mop::Ap { .. } | Mop::Mv { .. } | Mop::Ins { .. } | Mop::Del { .. } => {}
            }
            m
        })
        .collect()
}

impl WorkerTarget {
    /// A target at `url` (base URL, without `/v1/txn`). Hosted URLs must
    /// use https and need `budget`.
    pub fn new(
        url: &str,
        secret: &str,
        backend: Backend,
        schema: &Schema,
        budget: Option<Budget>,
    ) -> Result<Self, TargetError> {
        let ep = HttpEndpoint::parse(url)?;
        let hosted = ep.hosted();
        if hosted && budget.is_none() {
            return Err(TargetError::BudgetExhausted(
                "a hosted Worker target needs a budget".into(),
            ));
        }
        let client = ep.client()?;
        Ok(WorkerTarget {
            inner: Arc::new(Inner {
                endpoint: ep.join("/v1/txn"),
                secret: secret.to_string(),
                backend,
                tables: schema.tables().to_vec(),
                client,
            }),
            caps: Capabilities {
                ops: crate::sqlite::sqlite_family_ops(),
                levels: vec![Isolation::Serializable],
                endpoints: vec![EndpointKind::Primary],
                interactive: false,
                hosted,
            },
            budget: if hosted { budget } else { None },
        })
    }
}

impl Inner {
    /// Send one transaction. `Ok` carries the decoded body; `Err` carries
    /// the outcome to record when no usable body came back.
    async fn post(&self, txn: &[Mop], bookmark: Option<&str>) -> Result<TxnResponse, TxnOutcome> {
        let body = TxnRequest {
            backend: self.backend,
            tables: &self.tables,
            txn: strip_results(txn),
            bookmark,
            level: "serializable",
        };
        let resp = self
            .client
            .post(self.endpoint.clone())
            .bearer_auth(&self.secret)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                // A refused connection never delivered the request.
                let undelivered = e.is_connect() || e.is_builder();
                let error = format!("connection: {}", e.without_url());
                if undelivered {
                    TxnOutcome::Fail { error }
                } else {
                    TxnOutcome::Info {
                        error,
                        partial: Vec::new(),
                    }
                }
            })?;
        let status = resp.status();
        // A body that is too large or cut off may follow a commit.
        let text = read_capped(resp, MAX_RESPONSE_BYTES)
            .await
            .map_err(|e| TxnOutcome::Info {
                error: match e {
                    BodyError::TooLarge => format!("protocol: {e}"),
                    BodyError::Io(m) => format!("connection: {m}"),
                },
                partial: Vec::new(),
            })?;
        let code = || {
            serde_json::from_slice::<TxnResponse>(&text)
                .ok()
                .and_then(|r| r.error)
        };
        match status.as_u16() {
            200 => serde_json::from_slice(&text).map_err(|_| TxnOutcome::Info {
                error: "protocol: malformed response".into(),
                partial: Vec::new(),
            }),
            // Rejected before the transaction ran.
            400 => Err(TxnOutcome::Fail {
                error: "bad-request".into(),
            }),
            401 => Err(TxnOutcome::Fail {
                error: "unauthorized".into(),
            }),
            404 => Err(TxnOutcome::Fail {
                error: "not-found".into(),
            }),
            413 => Err(TxnOutcome::Fail {
                error: "too-large".into(),
            }),
            // `quota-exhausted` (the Worker's daily cap) or `rate-limited`.
            429 => Err(TxnOutcome::Fail {
                error: code()
                    .filter(|c| c == QUOTA_EXHAUSTED)
                    .unwrap_or_else(|| "rate-limited".into()),
            }),
            // `internal` (500) may have committed.
            s => Err(TxnOutcome::Info {
                error: code().unwrap_or_else(|| format!("http {s}")),
                partial: Vec::new(),
            }),
        }
    }
}

fn outcome(r: TxnResponse, sent: usize) -> TxnOutcome {
    let error = r.error.unwrap_or_default();
    match r.status.as_str() {
        "ok" if r.txn.len() == sent => TxnOutcome::Ok(r.txn),
        "ok" => TxnOutcome::Info {
            error: "protocol: wrong result count".into(),
            partial: Vec::new(),
        },
        "fail" => TxnOutcome::Fail { error },
        _ => TxnOutcome::Info {
            error,
            partial: r.txn,
        },
    }
}

impl WorkerTarget {
    /// A one-off client for the given table list, sharing credentials.
    fn probe(&self, tables: Vec<String>) -> Inner {
        Inner {
            endpoint: self.inner.endpoint.clone(),
            secret: self.inner.secret.clone(),
            backend: self.inner.backend,
            tables,
            client: self.inner.client.clone(),
        }
    }
}

impl Target for WorkerTarget {
    fn name(&self) -> &str {
        match self.inner.backend {
            Backend::D1 => "d1",
            Backend::Do => "do",
        }
    }

    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn budget(&self) -> Option<&Budget> {
        self.budget.as_ref()
    }

    fn init<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        // The client never sends DDL: an init request (one insert of row 0
        // into the sentinel table) makes the Worker create the sentinel and
        // the named tables (docs/schema/worker-contract.md, "Sentinel").
        Box::pin(async move {
            let mut names = vec![SENTINEL_TABLE.to_string()];
            names.extend(tables.iter().filter(|t| *t != SENTINEL_TABLE).cloned());
            let txn = [Mop::Ins {
                tbl: 0,
                id: 0,
                tok: 0,
                attr: 0,
                wbit: 0,
                grp: 0,
            }];
            match self.probe(names).post(&txn, None).await {
                Ok(r) if r.status == "ok" => Ok(()),
                Ok(r) if r.error.as_deref() == Some("unique-violation") => Ok(()),
                Err(TxnOutcome::Fail { error }) if error == "unique-violation" => Ok(()),
                Ok(r) => Err(TargetError::Connection(format!(
                    "init refused: {}",
                    r.error.unwrap_or_default()
                ))),
                Err(_) => Err(TargetError::Connection("init request failed".into())),
            }
        })
    }

    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        // The contract has no DDL and no sentinel query, so the probe is a
        // read of row 0 of the sentinel table, which must be in the
        // Worker's allowlist and exist; any other answer means "missing".
        Box::pin(async move {
            let probe = self.probe(vec![SENTINEL_TABLE.to_string()]);
            let txn = [Mop::R {
                tbl: 0,
                id: 0,
                lock: false,
                out: None,
            }];
            match probe.post(&txn, None).await {
                // Initialised only if row 0 exists: `no-sentinel` (a `fail`)
                // or an empty trace means `anomaly init` was not run.
                Ok(r) => Ok(r.status == "ok"
                    && matches!(r.txn.first(), Some(Mop::R { out: Some(t), .. }) if !t.is_empty())),
                Err(TxnOutcome::Fail { .. }) => Ok(false),
                Err(_) => Err(TargetError::Connection("sentinel probe failed".into())),
            }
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
            Ok(Box::new(WorkerSession {
                inner: Arc::clone(&self.inner),
                bookmark: None,
            }) as Box<dyn Session>)
        })
    }

    fn teardown<'a>(&'a self, _tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        // The contract has no DDL; tables persist on the Worker side.
        Box::pin(async {
            Err(TargetError::Unsupported(
                "teardown (the Worker contract has no DDL)".into(),
            ))
        })
    }
}

/// A session: the last bookmark received.
pub struct WorkerSession {
    inner: Arc<Inner>,
    bookmark: Option<String>,
}

impl WorkerSession {
    async fn run_txn(&mut self, txn: &[Mop], level: Isolation) -> TxnOutcome {
        let too_big = txn.iter().any(|m| {
            matches!(m, Mop::Ins { wbit, .. } | Mop::Ups { wbit, .. } if *wbit > MAX_WORKER_WBIT)
        });
        if too_big {
            return TxnOutcome::Fail {
                error: format!("bad-request: wbit above {MAX_WORKER_WBIT}"),
            };
        }
        if level != Isolation::Serializable {
            return TxnOutcome::Fail {
                error: format!("unsupported: isolation level {level:?}"),
            };
        }
        match self.inner.post(txn, self.bookmark.as_deref()).await {
            Ok(r) => {
                if let Some(b) = &r.bookmark {
                    self.bookmark = Some(b.clone());
                }
                outcome(r, txn.len())
            }
            Err(o) => o,
        }
    }
}

impl Session for WorkerSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(self.run_txn(txn, level))
    }

    fn endpoint(&self) -> EndpointKind {
        EndpointKind::Primary
    }
}
