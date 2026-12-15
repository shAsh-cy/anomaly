//! Appends history lines as they happen: the header first, then each
//! invoke and completion with a monotonic time relative to run start.
//! Index and time are assigned under one lock, so both are monotone in
//! file order.

use crate::error::RunnerError;
use anomaly_history::{Header, Mop, Op, OpType};
use anomaly_target::EndpointKind;
use serde::Serialize;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

/// Counts of recorded operations by type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct OpCounts {
    /// Invocations.
    pub invoke: u64,
    /// Committed.
    pub ok: u64,
    /// Not committed.
    pub fail: u64,
    /// Unknown.
    pub info: u64,
}

struct Inner {
    out: BufWriter<File>,
    next: u64,
    bytes: u64,
    counts: OpCounts,
    error: Option<String>,
}

/// Writes `history.jsonl`.
pub struct Recorder {
    start: Instant,
    inner: Mutex<Inner>,
}

/// Label of an endpoint in histories.
pub fn endpoint_label(e: EndpointKind) -> &'static str {
    match e {
        EndpointKind::Primary => "primary",
        EndpointKind::Replica => "replica",
        EndpointKind::Pooler => "pooler",
    }
}

/// One operation to record.
pub struct Entry<'a> {
    /// Client process.
    pub process: u32,
    /// Session.
    pub session: u32,
    /// Lifecycle step.
    pub kind: OpType,
    /// Micro-operations.
    pub txn: &'a [Mop],
    /// Endpoint used.
    pub endpoint: EndpointKind,
    /// Error text for `fail` and `info`.
    pub error: Option<String>,
}

impl Recorder {
    /// Create `path` and write the header.
    pub fn create(path: &Path, header: &Header) -> Result<Self, RunnerError> {
        let f =
            File::create(path).map_err(|e| RunnerError::Io(format!("{}: {e}", path.display())))?;
        let mut out = BufWriter::new(f);
        let line = serde_json::to_string(header).map_err(|e| RunnerError::Io(e.to_string()))?;
        writeln!(out, "{line}").map_err(|e| RunnerError::Io(e.to_string()))?;
        Ok(Recorder {
            start: Instant::now(),
            inner: Mutex::new(Inner {
                out,
                next: 0,
                bytes: line.len() as u64 + 1,
                counts: OpCounts::default(),
                error: None,
            }),
        })
    }

    /// Nanoseconds since the run started.
    pub fn now_ns(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    /// Append one operation; returns its index.
    pub fn record(&self, e: &Entry<'_>) -> u64 {
        let Ok(mut g) = self.inner.lock() else {
            return 0;
        };
        let op = Op {
            index: g.next,
            process: e.process,
            session: e.session,
            kind: e.kind,
            time: self.now_ns(),
            txn: e.txn.to_vec(),
            endpoint: Some(endpoint_label(e.endpoint).to_string()),
            error: e.error.clone(),
        };
        g.next += 1;
        match e.kind {
            OpType::Invoke => g.counts.invoke += 1,
            OpType::Ok => g.counts.ok += 1,
            OpType::Fail => g.counts.fail += 1,
            OpType::Info => g.counts.info += 1,
        }
        let line = serde_json::to_string(&op).unwrap_or_default();
        g.bytes += line.len() as u64 + 1;
        if let Err(err) = writeln!(g.out, "{line}") {
            g.error.get_or_insert(err.to_string());
        }
        op.index
    }

    /// Bytes of history written so far, header included.
    pub fn bytes(&self) -> u64 {
        self.inner.lock().map_or(0, |g| g.bytes)
    }

    /// Counts so far.
    pub fn counts(&self) -> OpCounts {
        self.inner
            .lock()
            .map_or_else(|_| OpCounts::default(), |g| g.counts)
    }

    /// Flush the file; reports the first write error, if any.
    pub fn finish(&self) -> Result<OpCounts, RunnerError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| RunnerError::Io("recorder poisoned".into()))?;
        g.out.flush().map_err(|e| RunnerError::Io(e.to_string()))?;
        match g.error.take() {
            Some(e) => Err(RunnerError::Io(e)),
            None => Ok(g.counts),
        }
    }
}
