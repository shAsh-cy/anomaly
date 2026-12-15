//! Client processes and the nemesis loop.

use crate::RunConfig;
use crate::fault::{FaultEvent, Nemesis};
use crate::ledger::{CostModel, Ledger, Pacer};
use crate::recorder::{Entry, Recorder};
use crate::source::TxnSource;
use anomaly_history::rng::SplitMix64;
use anomaly_history::{Mop, OpType};
use anomaly_target::{EndpointKind, Session, Target, TxnOutcome, Usage};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// Budget state shared by the processes of a hosted run.
pub(crate) struct Budgeting {
    pub(crate) ledger: Ledger,
    pub(crate) cost: CostModel,
    pub(crate) compute_charged: u64,
    pub(crate) started: Instant,
}

impl Budgeting {
    /// Reserve the cost of `txn` (its cleanup included) plus compute
    /// accrued so far.
    fn reserve(&mut self, txn: &[Mop]) -> Result<(), String> {
        let mut u = self.cost.before(txn);
        let total = self
            .cost
            .compute(self.started.elapsed() + self.cost.idle_tail);
        u.milli_cu_hours = total.saturating_sub(self.compute_charged);
        self.ledger.try_charge(&u)?;
        self.compute_charged = total;
        Ok(())
    }

    fn after(&mut self, done: &[Mop]) {
        let egress = self.cost.egress(done);
        self.ledger.charge(&Usage {
            egress_bytes: egress,
            ..Usage::default()
        });
        // A failed write of the ledger is retried on the next charge and
        // at the end of the run, where it is reported.
        let _ = self.ledger.persist();
    }
}

/// State shared by every process.
pub(crate) struct Ctx<S> {
    pub(crate) target: Arc<dyn Target>,
    pub(crate) source: Mutex<S>,
    pub(crate) rec: Recorder,
    pub(crate) cfg: RunConfig,
    pub(crate) deadline: Instant,
    pub(crate) stop: watch::Sender<bool>,
    pub(crate) reason: Mutex<Option<String>>,
    pub(crate) fatal: Mutex<Option<String>>,
    pub(crate) started: AtomicU64,
    pub(crate) next_session: AtomicU32,
    pub(crate) budget: Option<Mutex<Budgeting>>,
    pub(crate) pacer: Option<Pacer>,
    pub(crate) rng: Mutex<SplitMix64>,
}

/// Errors that a retry under a new transaction cannot fix.
fn retryable(error: &str) -> bool {
    ![
        "unique-violation",
        "unsupported",
        "bad-request",
        "unauthorized",
        "too-large",
        "not-found",
        "row-missing",
        "quota-exhausted",
        "result-too-large",
    ]
    .iter()
    .any(|p| error.starts_with(p))
}

impl<S: TxnSource> Ctx<S> {
    pub(crate) fn halt(&self, reason: &str) {
        if let Ok(mut r) = self.reason.lock() {
            r.get_or_insert_with(|| reason.to_string());
        }
        self.stop.send_replace(true);
    }

    fn stopped(&self) -> bool {
        if *self.stop.borrow() {
            return true;
        }
        if Instant::now() >= self.deadline {
            self.halt("duration reached");
            return true;
        }
        // One run may not outgrow the retention cap on its own.
        if self.rec.bytes() >= self.cfg.retention.max_bytes {
            self.halt("history size cap reached");
            return true;
        }
        false
    }

    fn next_planned(&self, process: u32) -> Option<crate::source::Planned> {
        if let Some(max) = self.cfg.max_txns
            && self.started.fetch_add(1, Ordering::SeqCst) >= max
        {
            self.halt("transaction limit reached");
            return None;
        }
        let p = self.source.lock().ok()?.next(process);
        if p.is_none() {
            self.halt("workload finished");
        }
        p
    }

    fn rand_below(&self, n: u64) -> u64 {
        self.rng.lock().map_or(0, |mut r| r.below(n))
    }

    async fn open(&self, ep: EndpointKind) -> Option<Box<dyn Session>> {
        let mut backoff = Duration::from_millis(50);
        while !self.stopped() {
            if let Ok(s) = self.target.connect(ep).await {
                return Some(s);
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(1));
        }
        None
    }

    fn timeout_for_txn(&self) -> Duration {
        match self.cfg.faults.timeout {
            Some(t) if self.rand_below(100) < t.percent => {
                Duration::from_millis(self.rand_below(t.max_ms + 1))
            }
            _ => self.cfg.txn_timeout,
        }
    }

    fn pick_endpoint(&self, current: EndpointKind, count: u64) -> EndpointKind {
        let eps = &self.target.capabilities().endpoints;
        let every = self.cfg.faults.hop_every;
        if every == 0 || count % every != every - 1 || eps.is_empty() {
            return current;
        }
        let i = usize::try_from(self.rand_below(eps.len() as u64)).unwrap_or(0);
        eps[i]
    }

    fn reserve(&self, txn: &[Mop]) -> bool {
        let Some(b) = &self.budget else { return true };
        let res = b
            .lock()
            .map_err(|_| "budget state poisoned".to_string())
            .and_then(|mut g| g.reserve(txn));
        match res {
            Ok(()) => true,
            Err(e) => {
                self.halt(&format!("budget: {e}"));
                false
            }
        }
    }

    fn settle(&self, outcome: &TxnOutcome) {
        if let (Some(b), TxnOutcome::Ok(done)) = (&self.budget, outcome)
            && let Ok(mut g) = b.lock()
        {
            g.after(done);
        }
    }
}

/// Identity of a logical client. A process that saw `info` is retired
/// (Jepsen style) and replaced by a new process and session id, because
/// its abandoned transaction may still be in flight.
struct Client {
    process: u32,
    session: u32,
    endpoint: EndpointKind,
    conn: Option<Box<dyn Session>>,
}

/// One client process.
pub(crate) async fn run_process<S: TxnSource>(ctx: Arc<Ctx<S>>, w: u32) {
    let mut c = Client {
        process: w,
        session: w,
        endpoint: EndpointKind::Primary,
        conn: None,
    };
    let mut retry: Option<(Vec<Mop>, u32)> = None;
    let mut count = 0u64;
    loop {
        if ctx.stopped() {
            break;
        }
        let (txn, want, attempt) = match retry.take() {
            Some((t, a)) => (t, None, a),
            None => match ctx.next_planned(c.process) {
                Some(p) => (p.txn, p.endpoint, 0),
                None => break,
            },
        };
        if let Err(k) = ctx.target.capabilities().supports_txn(&txn) {
            let msg = format!("operation {k:?} is not supported by {}", ctx.target.name());
            if let Ok(mut f) = ctx.fatal.lock() {
                f.get_or_insert(msg.clone());
            }
            ctx.halt(&msg);
            break;
        }
        let ep = want.unwrap_or_else(|| ctx.pick_endpoint(c.endpoint, count));
        count += 1;
        if ep != c.endpoint || c.conn.is_none() {
            c.conn = ctx.open(ep).await;
            c.endpoint = ep;
        }
        if c.conn.is_none() {
            break;
        }
        if let Some(p) = &ctx.pacer {
            p.acquire().await;
        }
        if !ctx.reserve(&txn) {
            break;
        }
        let outcome = execute(&ctx, &mut c, &txn).await;
        if matches!(&outcome, TxnOutcome::Fail { error } if error.starts_with("quota-exhausted")) {
            // The Worker's own daily cap: nothing more will run today.
            ctx.halt("budget: the Worker's daily quota is exhausted");
            break;
        }
        if let TxnOutcome::Fail { error } = &outcome
            && attempt < ctx.cfg.faults.retries
            && retryable(error)
        {
            let fresh = ctx
                .source
                .lock()
                .map(|mut s| s.retoken(&txn))
                .unwrap_or(txn);
            retry = Some((fresh, attempt + 1));
        }
    }
}

fn entry<'a>(c: &Client, kind: OpType, txn: &'a [Mop], error: Option<String>) -> Entry<'a> {
    Entry {
        process: c.process,
        session: c.session,
        kind,
        txn,
        endpoint: c.endpoint,
        error,
    }
}

async fn execute<S: TxnSource>(ctx: &Ctx<S>, c: &mut Client, txn: &[Mop]) -> TxnOutcome {
    ctx.rec.record(&entry(c, OpType::Invoke, txn, None));
    let limit = ctx.timeout_for_txn();
    let Some(conn) = c.conn.as_mut() else {
        return TxnOutcome::Fail {
            error: "connection: none".into(),
        };
    };
    let outcome = match tokio::time::timeout(limit, conn.execute(txn, ctx.cfg.level)).await {
        Ok(o) => o,
        Err(_) => TxnOutcome::Info {
            error: format!(
                "timeout: client abandoned the transaction after {} ms",
                limit.as_millis()
            ),
            partial: Vec::new(),
        },
    };
    let e = match &outcome {
        TxnOutcome::Ok(done) => entry(c, OpType::Ok, done, None),
        TxnOutcome::Fail { error } => entry(c, OpType::Fail, txn, Some(error.clone())),
        TxnOutcome::Info { error, partial } => {
            let shown = if partial.len() == txn.len() {
                partial.as_slice()
            } else {
                txn
            };
            entry(c, OpType::Info, shown, Some(error.clone()))
        }
    };
    ctx.rec.record(&e);
    ctx.settle(&outcome);
    if matches!(outcome, TxnOutcome::Info { .. }) {
        c.conn = None;
        c.process += ctx.cfg.processes;
        c.session = ctx.next_session.fetch_add(1, Ordering::SeqCst);
    }
    outcome
}

/// Inject side-effect faults until the run stops.
pub(crate) async fn nemesis_loop<S: TxnSource>(
    ctx: Arc<Ctx<S>>,
    nem: Arc<dyn Nemesis>,
) -> Vec<FaultEvent> {
    let plan = ctx.cfg.faults.clone();
    let mut events = Vec::new();
    if plan.nemesis.is_empty() {
        return events;
    }
    let mut rng = SplitMix64::new(ctx.cfg.header.seed ^ 0x6E65_6D65_7369_7300);
    let mut stop = ctx.stop.subscribe();
    let interval = plan.interval_ms.max(1);
    for i in 0.. {
        let wait = Duration::from_millis(interval / 2 + rng.below(interval + 1));
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            _ = stop.wait_for(|s| *s) => break,
        }
        if ctx.stopped() {
            break;
        }
        let fault = plan.nemesis[i % plan.nemesis.len()];
        let time = ctx.rec.now_ns();
        let (ok, result) = match nem.inject(&fault).await {
            Ok(r) => (true, r),
            Err(e) => (false, e),
        };
        events.push(FaultEvent {
            time,
            fault,
            result,
            ok,
        });
    }
    events
}

#[cfg(test)]
mod tests {
    use super::retryable;

    #[test]
    fn retry_policy() {
        assert!(retryable("serialization-failure: 40001"));
        assert!(retryable("connection: reset"));
        assert!(!retryable("unique-violation"));
        assert!(!retryable("row-missing"));
        assert!(!retryable("quota-exhausted"));
        assert!(!retryable("result-too-large"));
        assert!(retryable("rate-limited"));
    }
}
