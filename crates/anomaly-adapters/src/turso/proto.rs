//! JSON-lines protocol between the runner and a Turso engine running in a
//! child process (`anomaly serve-turso`), and the server loop.

use super::{TursoMode, TursoSession, TursoTarget};
use crate::common::Schema;
use anomaly_history::Mop;
use anomaly_target::{Isolation, Target, TxnOutcome};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex, mpsc};

/// A command to the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum Cmd {
    /// Open session `session`.
    Open {
        /// Session id chosen by the client.
        session: u64,
    },
    /// Close a session.
    Close {
        /// Session id.
        session: u64,
    },
    /// Run a transaction on a session.
    Txn {
        /// Session id.
        session: u64,
        /// Isolation level.
        level: Isolation,
        /// Micro-operations.
        txn: Vec<Mop>,
    },
    /// Create tables and the sentinel.
    Init {
        /// Table names.
        tables: Vec<String>,
    },
    /// Whether the sentinel exists.
    HasSentinel,
    /// Drop tables.
    Teardown {
        /// Table names.
        tables: Vec<String>,
    },
}

/// A request line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Correlation id.
    pub id: u64,
    /// Command.
    #[serde(flatten)]
    pub cmd: Cmd,
}

/// Transaction status on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Committed.
    Ok,
    /// Not committed.
    Fail,
    /// Unknown.
    Info,
}

/// A reply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "r", rename_all = "kebab-case")]
pub enum Reply {
    /// Command done.
    Done,
    /// Boolean answer.
    Bool {
        /// Value.
        value: bool,
    },
    /// Transaction outcome.
    Outcome {
        /// Status.
        status: Status,
        /// Micro-operations with results (`ok`) or partial results (`info`).
        txn: Vec<Mop>,
        /// Error text.
        error: Option<String>,
    },
    /// Command failed; nothing was committed by it.
    Error {
        /// Message.
        msg: String,
    },
}

/// A response line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    /// Correlation id of the request.
    pub id: u64,
    /// Reply.
    #[serde(flatten)]
    pub reply: Reply,
}

impl From<TxnOutcome> for Reply {
    fn from(o: TxnOutcome) -> Self {
        match o {
            TxnOutcome::Ok(txn) => Reply::Outcome {
                status: Status::Ok,
                txn,
                error: None,
            },
            TxnOutcome::Fail { error } => Reply::Outcome {
                status: Status::Fail,
                txn: Vec::new(),
                error: Some(error),
            },
            TxnOutcome::Info { error, partial } => Reply::Outcome {
                status: Status::Info,
                txn: partial,
                error: Some(error),
            },
        }
    }
}

impl Reply {
    /// The transaction outcome carried by this reply. Anything but an
    /// outcome is a protocol error, and the transaction's fate is unknown.
    pub fn into_outcome(self) -> TxnOutcome {
        match self {
            Reply::Outcome {
                status: Status::Ok,
                txn,
                ..
            } => TxnOutcome::Ok(txn),
            Reply::Outcome {
                status: Status::Fail,
                error,
                ..
            } => TxnOutcome::Fail {
                error: error.unwrap_or_default(),
            },
            Reply::Outcome {
                status: Status::Info,
                error,
                txn,
            } => TxnOutcome::Info {
                error: error.unwrap_or_default(),
                partial: txn,
            },
            Reply::Error { msg } => TxnOutcome::Fail { error: msg },
            Reply::Done | Reply::Bool { .. } => TxnOutcome::Info {
                error: "protocol: unexpected reply".into(),
                partial: Vec::new(),
            },
        }
    }
}

type Sessions = Arc<Mutex<HashMap<u64, Arc<Mutex<TursoSession>>>>>;

async fn handle(target: &TursoTarget, sessions: &Sessions, cmd: Cmd) -> Reply {
    let res = match cmd {
        Cmd::Open { session } => match target.session() {
            Ok(s) => {
                sessions
                    .lock()
                    .await
                    .insert(session, Arc::new(Mutex::new(s)));
                Ok(Reply::Done)
            }
            Err(e) => Err(e),
        },
        Cmd::Close { session } => {
            sessions.lock().await.remove(&session);
            Ok(Reply::Done)
        }
        Cmd::Txn {
            session,
            level,
            txn,
        } => {
            let s = sessions.lock().await.get(&session).cloned();
            match s {
                Some(s) => Ok(s.lock().await.run_txn(&txn, level).await.into()),
                None => Ok(Reply::Error {
                    msg: "connection: no such session".into(),
                }),
            }
        }
        Cmd::Init { tables } => target.init(&tables).await.map(|()| Reply::Done),
        Cmd::HasSentinel => target
            .has_sentinel()
            .await
            .map(|value| Reply::Bool { value }),
        Cmd::Teardown { tables } => target.teardown(&tables).await.map(|()| Reply::Done),
    };
    res.unwrap_or_else(|e| Reply::Error { msg: e.to_string() })
}

/// Serve requests from `input` until it closes, writing responses to
/// `output`. Requests run concurrently; responses carry their request id.
pub async fn serve<R, W>(target: TursoTarget, input: R, mut output: W) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let target = Arc::new(target);
    let sessions: Sessions = Arc::default();
    let (tx, mut rx) = mpsc::unbounded_channel::<Response>();
    let writer = tokio::spawn(async move {
        while let Some(resp) = rx.recv().await {
            let mut line = serde_json::to_string(&resp).unwrap_or_default();
            line.push('\n');
            if output.write_all(line.as_bytes()).await.is_err() || output.flush().await.is_err() {
                break;
            }
        }
    });
    let mut lines = input.lines();
    while let Some(line) = lines.next_line().await? {
        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(_) => continue, // Malformed lines have no id to answer.
        };
        let (target, sessions, tx) = (Arc::clone(&target), Arc::clone(&sessions), tx.clone());
        tokio::spawn(async move {
            let reply = handle(&target, &sessions, req.cmd).await;
            let _ = tx.send(Response { id: req.id, reply });
        });
    }
    drop(tx);
    let _ = writer.await;
    Ok(())
}

/// Entry point of `anomaly serve-turso`: serve stdin and stdout. The
/// standard streams are bridged through in-memory pipes on two threads,
/// since the workspace builds tokio without its stdio feature.
pub async fn serve_stdio(path: &Path, mode: TursoMode, schema: Schema) -> std::io::Result<()> {
    use std::io::{BufRead, Write};
    let target = TursoTarget::open(path, mode, schema)
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let rt = tokio::runtime::Handle::current();
    let (mut in_w, in_r) = tokio::io::duplex(1 << 16);
    let (out_w, out_r) = tokio::io::duplex(1 << 16);
    let h = rt.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(mut line) = line else { break };
            line.push('\n');
            if h.block_on(in_w.write_all(line.as_bytes())).is_err() {
                break;
            }
        }
    });
    let writer = std::thread::spawn(move || {
        let mut lines = tokio::io::BufReader::new(out_r).lines();
        let mut stdout = std::io::stdout().lock();
        while let Ok(Some(line)) = rt.block_on(lines.next_line()) {
            if writeln!(stdout, "{line}")
                .and_then(|()| stdout.flush())
                .is_err()
            {
                break;
            }
        }
    });
    serve(target, tokio::io::BufReader::new(in_r), out_w).await?;
    tokio::task::spawn_blocking(move || writer.join())
        .await
        .map_err(std::io::Error::other)?
        .map_err(|_| std::io::Error::other("stdout thread panicked"))
}
