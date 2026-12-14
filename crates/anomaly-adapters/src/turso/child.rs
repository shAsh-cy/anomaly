//! Turso engine in a child process (`anomaly serve-turso`), so that a
//! fault can kill it with SIGKILL mid-transaction. A transaction whose
//! request was written but never answered is `info`; one that could not be
//! written is `fail`. The engine is restarted on the next use.

use super::proto::{Cmd, Reply, Request, Response};
use super::{TursoMode, capabilities};
use anomaly_history::Mop;
use anomaly_target::{
    BoxFuture, Budget, Capabilities, EndpointKind, Isolation, Session, Target, TargetError,
    TxnOutcome,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex, oneshot};

/// How a call to the engine failed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum CallError {
    /// The request was not delivered.
    NotSent(String),
    /// The request was delivered and no reply came.
    Lost,
}

type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<Reply>>>>;

/// One running engine process.
struct Engine {
    stdin: Mutex<ChildStdin>,
    pending: Pending,
    alive: Arc<AtomicBool>,
    next_id: AtomicU64,
    child: StdMutex<Child>,
}

impl Engine {
    fn spawn(program: &PathBuf, args: &[String]) -> Result<Self, TargetError> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| TargetError::Connection(format!("spawn engine: {e}")))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(TargetError::Connection("engine pipes unavailable".into()));
        };
        let pending: Pending = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (p, a) = (Arc::clone(&pending), Arc::clone(&alive));
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(resp) = serde_json::from_str::<Response>(&line) {
                    let tx = p.lock().ok().and_then(|mut m| m.remove(&resp.id));
                    if let Some(tx) = tx {
                        let _ = tx.send(resp.reply);
                    }
                }
            }
            a.store(false, Ordering::SeqCst);
            // Dropping the senders wakes every waiter with "lost".
            if let Ok(mut m) = p.lock() {
                m.clear();
            }
        });
        Ok(Engine {
            stdin: Mutex::new(stdin),
            pending,
            alive,
            next_id: AtomicU64::new(1),
            child: StdMutex::new(child),
        })
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    async fn call(&self, cmd: Cmd) -> Result<Reply, CallError> {
        if !self.alive() {
            return Err(CallError::NotSent("engine exited".into()));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| CallError::NotSent("engine state poisoned".into()))?
            .insert(id, tx);
        let mut line = serde_json::to_string(&Request { id, cmd })
            .map_err(|e| CallError::NotSent(e.to_string()))?;
        line.push('\n');
        let wrote = {
            let mut w = self.stdin.lock().await;
            w.write_all(line.as_bytes()).await.and(w.flush().await)
        };
        if let Err(e) = wrote {
            if let Ok(mut m) = self.pending.lock() {
                m.remove(&id);
            }
            return Err(CallError::NotSent(e.to_string()));
        }
        rx.await.map_err(|_| CallError::Lost)
    }

    fn kill(&self) {
        if let Ok(mut c) = self.child.lock() {
            // SIGKILL on Unix.
            let _ = c.start_kill();
        }
    }
}

/// Shared state: the current engine, replaced after it dies.
struct Shared {
    program: PathBuf,
    args: Vec<String>,
    engine: Mutex<Option<Arc<Engine>>>,
    next_session: AtomicU64,
}

impl Shared {
    async fn engine(&self) -> Result<Arc<Engine>, TargetError> {
        let mut cur = self.engine.lock().await;
        if let Some(e) = cur.as_ref().filter(|e| e.alive()) {
            return Ok(Arc::clone(e));
        }
        let e = Arc::new(Engine::spawn(&self.program, &self.args)?);
        *cur = Some(Arc::clone(&e));
        Ok(e)
    }

    async fn call(&self, cmd: Cmd) -> Result<Reply, TargetError> {
        match self.engine().await?.call(cmd).await {
            Ok(Reply::Error { msg }) => Err(TargetError::Connection(msg)),
            Ok(r) => Ok(r),
            Err(CallError::NotSent(m)) => Err(TargetError::Connection(m)),
            Err(CallError::Lost) => Err(TargetError::Connection("engine exited".into())),
        }
    }
}

/// A Turso engine in a child process.
pub struct TursoChildTarget {
    shared: Arc<Shared>,
    mode: TursoMode,
    caps: Capabilities,
}

impl TursoChildTarget {
    /// Run `program args...` as the engine; it must speak the protocol in
    /// [`super::proto`] on stdin and stdout (`anomaly serve-turso ...`).
    pub fn new(program: PathBuf, args: Vec<String>, mode: TursoMode) -> Self {
        TursoChildTarget {
            shared: Arc::new(Shared {
                program,
                args,
                engine: Mutex::new(None),
                next_session: AtomicU64::new(1),
            }),
            mode,
            caps: capabilities(mode),
        }
    }

    /// Kill the engine with SIGKILL. The next call starts a new one.
    pub async fn kill_engine(&self) {
        if let Some(e) = self.shared.engine.lock().await.as_ref() {
            e.kill();
        }
    }
}

impl Target for TursoChildTarget {
    fn name(&self) -> &str {
        match self.mode {
            TursoMode::Default => "turso-child",
            TursoMode::Mvcc => "turso-mvcc-child",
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
            self.shared
                .call(Cmd::Init {
                    tables: tables.to_vec(),
                })
                .await
                .map(drop)
        })
    }

    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        Box::pin(async move {
            match self.shared.call(Cmd::HasSentinel).await? {
                Reply::Bool { value } => Ok(value),
                _ => Err(TargetError::Connection("protocol: unexpected reply".into())),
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
            let mut s = ChildSession {
                shared: Arc::clone(&self.shared),
                bound: None,
            };
            s.bind().await?;
            Ok(Box::new(s) as Box<dyn Session>)
        })
    }

    fn teardown<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            self.shared
                .call(Cmd::Teardown {
                    tables: tables.to_vec(),
                })
                .await
                .map(drop)
        })
    }
}

/// A session inside the engine process.
pub struct ChildSession {
    shared: Arc<Shared>,
    bound: Option<(Arc<Engine>, u64)>,
}

impl ChildSession {
    async fn bind(&mut self) -> Result<(), TargetError> {
        let engine = self.shared.engine().await?;
        let id = self.shared.next_session.fetch_add(1, Ordering::SeqCst);
        match engine.call(Cmd::Open { session: id }).await {
            Ok(Reply::Done) => {
                self.bound = Some((engine, id));
                Ok(())
            }
            Ok(Reply::Error { msg }) => Err(TargetError::Connection(msg)),
            Ok(_) => Err(TargetError::Connection("protocol: unexpected reply".into())),
            Err(_) => Err(TargetError::Connection("engine exited".into())),
        }
    }

    async fn run_txn(&mut self, txn: &[Mop], level: Isolation) -> TxnOutcome {
        if self.bound.as_ref().is_none_or(|(e, _)| !e.alive()) {
            self.bound = None;
            if let Err(e) = self.bind().await {
                return TxnOutcome::Fail {
                    error: e.to_string(),
                };
            }
        }
        let Some((engine, id)) = self.bound.clone() else {
            return TxnOutcome::Fail {
                error: "connection: not bound".into(),
            };
        };
        let cmd = Cmd::Txn {
            session: id,
            level,
            txn: txn.to_vec(),
        };
        match engine.call(cmd).await {
            Ok(r) => r.into_outcome(),
            Err(CallError::NotSent(m)) => TxnOutcome::Fail {
                error: format!("connection: {m}"),
            },
            Err(CallError::Lost) => TxnOutcome::Info {
                error: "connection: engine exited".into(),
                partial: Vec::new(),
            },
        }
    }
}

impl Session for ChildSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(self.run_txn(txn, level))
    }

    fn endpoint(&self) -> EndpointKind {
        EndpointKind::Primary
    }
}
