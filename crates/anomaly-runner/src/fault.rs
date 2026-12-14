//! Fault profiles. Client-side faults (timeouts, retries, endpoint hops)
//! are applied by the runner itself; side-effect faults (proxy delay, drop
//! and reset, backend termination, database restart, engine kill) go
//! through a [`Nemesis`] that the CLI composes for the target.

use anomaly_faultproxy::{FaultProxy, Mode};
use anomaly_target::BoxFuture;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

/// A side-effect fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "fault", rename_all = "kebab-case")]
pub enum Fault {
    /// Delay all proxied traffic for `hold_ms`.
    ProxyDelay {
        /// Added delay per chunk, in milliseconds.
        delay_ms: u64,
        /// How long the delay stays on.
        hold_ms: u64,
    },
    /// Stop forwarding through the proxy for `hold_ms`.
    ProxyDrop {
        /// How long forwarding stays off.
        hold_ms: u64,
    },
    /// Reset one proxied connection, chosen by the seed.
    ProxyReset,
    /// `pg_terminate_backend` on the run's backends (local PostgreSQL).
    TerminateBackend,
    /// Immediate shutdown and restart (local PostgreSQL).
    RestartDatabase,
    /// SIGKILL the child-process engine (local Turso).
    KillEngine,
}

/// Client-side abandonment: with probability `percent`/100 a transaction
/// gets a timeout drawn uniformly from `0..=max_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeoutFault {
    /// Percentage of transactions affected.
    pub percent: u64,
    /// Largest timeout, in milliseconds.
    pub max_ms: u64,
}

/// What faults a run applies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultPlan {
    /// Profile names as given on the command line.
    pub profile: Vec<String>,
    /// Client timeouts that abandon transactions (recorded `info`).
    pub timeout: Option<TimeoutFault>,
    /// Retries after `fail`, each under a new transaction with fresh
    /// tokens. 0 disables retries.
    pub retries: u32,
    /// Hop to a random endpoint every `hop_every` transactions (0: never).
    pub hop_every: u64,
    /// Side-effect faults, injected round robin.
    pub nemesis: Vec<Fault>,
    /// Mean time between side-effect faults, in milliseconds.
    pub interval_ms: u64,
}

/// One injected fault, recorded in `run.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FaultEvent {
    /// Nanoseconds since run start, on the history's clock.
    pub time: u64,
    /// The fault.
    #[serde(flatten)]
    pub fault: Fault,
    /// What happened, or why it failed.
    pub result: String,
    /// Whether the injection succeeded.
    pub ok: bool,
}

/// Injects side-effect faults.
pub trait Nemesis: Send + Sync {
    /// Inject `fault`; the future completes when the fault is over
    /// (healed). `Ok` carries a short description.
    fn inject<'a>(&'a self, fault: &'a Fault) -> BoxFuture<'a, Result<String, String>>;
}

/// Proxy faults through an [`anomaly_faultproxy::FaultProxy`].
pub struct ProxyNemesis {
    proxy: Arc<FaultProxy>,
}

impl ProxyNemesis {
    /// Faults on `proxy`.
    pub fn new(proxy: Arc<FaultProxy>) -> Self {
        ProxyNemesis { proxy }
    }

    async fn hold(&self, mode: Mode, hold_ms: u64) {
        self.proxy.set_global(mode);
        tokio::time::sleep(Duration::from_millis(hold_ms)).await;
        self.proxy.set_global(Mode::default());
    }
}

impl Nemesis for ProxyNemesis {
    fn inject<'a>(&'a self, fault: &'a Fault) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            match *fault {
                Fault::ProxyDelay { delay_ms, hold_ms } => {
                    let mode = Mode {
                        delay: Duration::from_millis(delay_ms),
                        ..Mode::default()
                    };
                    self.hold(mode, hold_ms).await;
                    Ok(format!("delayed {delay_ms} ms for {hold_ms} ms"))
                }
                Fault::ProxyDrop { hold_ms } => {
                    self.hold(
                        Mode {
                            drop: true,
                            ..Mode::default()
                        },
                        hold_ms,
                    )
                    .await;
                    Ok(format!("dropped for {hold_ms} ms"))
                }
                Fault::ProxyReset => Ok(match self.proxy.reset_random() {
                    Some(id) => format!("reset connection {id}"),
                    None => "no connection to reset".into(),
                }),
                other => Err(format!("{other:?} is not a proxy fault")),
            }
        })
    }
}
