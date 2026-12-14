//! Family B's setup transaction must finish before the workload starts.
//! The runner pulls transactions from its source without knowing which
//! one is the setup, so the gate sits in the target: sessions hold every
//! other transaction until the setup transaction has an outcome.
//!
//! Held transactions are recorded as invoked before the setup completes,
//! which only makes them concurrent with it in real time: a weaker
//! ordering constraint for the checker, never a stronger one.

use anomaly_history::Mop;
use anomaly_target::{
    BoxFuture, Budget, Capabilities, EndpointKind, Isolation, Session, Target, TargetError,
    TxnOutcome,
};
use std::sync::Arc;
use tokio::sync::watch;

/// A target whose sessions wait for the setup transaction.
pub struct SetupGate {
    inner: Arc<dyn Target>,
    setup_len: usize,
    done: Arc<watch::Sender<bool>>,
}

impl SetupGate {
    /// Gate `inner` on a setup transaction of `setup_len` inserts.
    pub fn new(inner: Arc<dyn Target>, setup_len: usize) -> Self {
        let done = Arc::new(watch::channel(false).0);
        SetupGate {
            inner,
            setup_len,
            done,
        }
    }
}

/// Whether `txn` is the setup transaction (or its retry): only inserts,
/// exactly as many as the setup holds.
fn is_setup(txn: &[Mop], len: usize) -> bool {
    txn.len() == len && txn.iter().all(|m| matches!(m, Mop::Ins { .. }))
}

struct GatedSession {
    inner: Box<dyn Session>,
    setup_len: usize,
    done: Arc<watch::Sender<bool>>,
}

impl Session for GatedSession {
    fn execute<'a>(&'a mut self, txn: &'a [Mop], level: Isolation) -> BoxFuture<'a, TxnOutcome> {
        Box::pin(async move {
            if is_setup(txn, self.setup_len) && !*self.done.borrow() {
                let out = self.inner.execute(txn, level).await;
                // Whatever the outcome, the workload then runs on what exists.
                self.done.send_replace(true);
                return out;
            }
            let mut rx = self.done.subscribe();
            // The sender lives as long as the gate; an error means it is gone.
            let _ = rx.wait_for(|d| *d).await;
            self.inner.execute(txn, level).await
        })
    }

    fn endpoint(&self) -> EndpointKind {
        self.inner.endpoint()
    }
}

impl Target for SetupGate {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }

    fn budget(&self) -> Option<&Budget> {
        self.inner.budget()
    }

    fn init<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        self.inner.init(tables)
    }

    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        self.inner.has_sentinel()
    }

    fn connect(
        &self,
        endpoint: EndpointKind,
    ) -> BoxFuture<'_, Result<Box<dyn Session>, TargetError>> {
        Box::pin(async move {
            let inner = self.inner.connect(endpoint).await?;
            Ok(Box::new(GatedSession {
                inner,
                setup_len: self.setup_len,
                done: Arc::clone(&self.done),
            }) as Box<dyn Session>)
        })
    }

    fn teardown<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        self.inner.teardown(tables)
    }
}

#[cfg(test)]
mod tests {
    use super::is_setup;
    use anomaly_history::Mop;

    #[test]
    fn recognises_the_setup_shape() {
        let ins = Mop::Ins {
            tbl: 0,
            id: 1,
            tok: 1,
            attr: 0,
            wbit: 0,
            grp: 0,
        };
        let ap = Mop::Ap {
            tbl: 0,
            id: 1,
            tok: 2,
        };
        assert!(is_setup(&[ins.clone(), ins.clone()], 2));
        assert!(!is_setup(std::slice::from_ref(&ins), 2));
        assert!(!is_setup(&[ins, ap], 2));
    }
}
