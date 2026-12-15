//! Quiet-host guard (ADR 0031). Before every measured run the 1-minute
//! load average must be below a threshold; the guard polls it for up to a
//! maximum wait and otherwise aborts that run with the load it saw. The
//! load source and the sleep are injected so the logic is tested without
//! a real host.

use serde_json::{Value, json};
use std::time::Duration;

/// Where the 1-minute load average comes from.
pub trait LoadSource {
    /// The current 1-minute load average, or `None` if unreadable.
    fn load1(&mut self) -> Option<f64>;
}

/// The load average of this host (`/proc/loadavg`).
pub struct ProcLoad;

impl LoadSource for ProcLoad {
    fn load1(&mut self) -> Option<f64> {
        super::host::load1()
    }
}

/// How the guard waits between polls.
pub trait Sleeper {
    /// Wait `d`.
    fn sleep(&mut self, d: Duration);
}

/// `std::thread::sleep`.
pub struct RealSleep;

impl Sleeper for RealSleep {
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Guard settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guard {
    /// Off for smoke runs: nothing waits and results are marked smoke.
    pub enabled: bool,
    /// A run starts only when the 1-minute load average is below this.
    pub max_load: f64,
    /// Longest wait for a quiet host before the run is aborted.
    pub max_wait: Duration,
    /// Interval between polls.
    pub poll: Duration,
}

impl Default for Guard {
    fn default() -> Self {
        Guard {
            enabled: true,
            max_load: 1.0,
            max_wait: Duration::from_secs(600),
            poll: Duration::from_secs(5),
        }
    }
}

/// What the guard decided for one run.
#[derive(Debug, Clone, PartialEq)]
pub enum Gate {
    /// The load fell below the threshold after `waited`.
    Quiet { load1: f64, waited: Duration },
    /// The guard is off (smoke run).
    Disabled { load1: Option<f64> },
    /// The run must not start.
    Aborted {
        load1: Option<f64>,
        waited: Duration,
        reason: String,
    },
}

impl Gate {
    /// JSON kept with the run.
    pub fn to_json(&self) -> Value {
        match self {
            Gate::Quiet { load1, waited } => {
                json!({"mode": "quiet", "load1": load1, "waited_seconds": waited.as_secs_f64()})
            }
            Gate::Disabled { load1 } => json!({"mode": "disabled", "load1": load1}),
            Gate::Aborted {
                load1,
                waited,
                reason,
            } => json!({"mode": "aborted", "load1": load1,
                         "waited_seconds": waited.as_secs_f64(), "reason": reason}),
        }
    }
}

impl Guard {
    /// Wait until the host is quiet, or give up after `max_wait`. Waiting
    /// time is the sum of the sleeps.
    pub fn wait(&self, src: &mut dyn LoadSource, sleep: &mut dyn Sleeper) -> Gate {
        if !self.enabled {
            return Gate::Disabled { load1: src.load1() };
        }
        let mut waited = Duration::ZERO;
        loop {
            let Some(load) = src.load1() else {
                return Gate::Aborted {
                    load1: None,
                    waited,
                    reason: "the 1-minute load average could not be read".into(),
                };
            };
            if load < self.max_load {
                return Gate::Quiet {
                    load1: load,
                    waited,
                };
            }
            if waited >= self.max_wait {
                return Gate::Aborted {
                    load1: Some(load),
                    waited,
                    reason: format!(
                        "1-minute load average {load:.2} not below {:.2} after waiting {} s",
                        self.max_load,
                        waited.as_secs()
                    ),
                };
            }
            if waited.is_zero() {
                eprintln!(
                    "bench: load average {load:.2}, waiting up to {} s for it to fall below {:.2}",
                    self.max_wait.as_secs(),
                    self.max_load
                );
            }
            let step = self.poll.max(Duration::from_millis(1));
            let step = step.min(self.max_wait.saturating_sub(waited));
            sleep.sleep(step);
            waited += step;
        }
    }

    /// Settings as JSON for the evidence file.
    pub fn to_json(self) -> Value {
        json!({"enabled": self.enabled, "max_load": self.max_load,
               "max_wait_seconds": self.max_wait.as_secs(), "poll_seconds": self.poll.as_secs_f64()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads in order, the last repeated.
    struct Script(Vec<Option<f64>>, usize);

    impl LoadSource for Script {
        fn load1(&mut self) -> Option<f64> {
            let v = self.0[self.1.min(self.0.len() - 1)];
            self.1 += 1;
            v
        }
    }

    #[derive(Default)]
    struct Fake(Vec<Duration>);

    impl Sleeper for Fake {
        fn sleep(&mut self, d: Duration) {
            self.0.push(d);
        }
    }

    fn guard(max_wait: u64, poll: u64) -> Guard {
        Guard {
            max_wait: Duration::from_secs(max_wait),
            poll: Duration::from_secs(poll),
            ..Guard::default()
        }
    }

    #[test]
    fn quiet_host_starts_at_once() {
        let mut s = Fake::default();
        let g = guard(600, 5).wait(&mut Script(vec![Some(0.3)], 0), &mut s);
        assert_eq!(
            g,
            Gate::Quiet {
                load1: 0.3,
                waited: Duration::ZERO
            }
        );
        assert_eq!(s.0.len(), 0);
        assert_eq!(g.to_json()["mode"], "quiet");
    }

    #[test]
    fn waits_until_the_load_falls() {
        let mut s = Fake::default();
        let src = vec![Some(3.0), Some(1.5), Some(1.0), Some(0.99)];
        let g = guard(600, 5).wait(&mut Script(src, 0), &mut s);
        assert_eq!(
            g,
            Gate::Quiet {
                load1: 0.99,
                waited: Duration::from_secs(15)
            }
        );
        assert_eq!(s.0, vec![Duration::from_secs(5); 3]);
    }

    #[test]
    fn aborts_after_the_maximum_wait() {
        let mut s = Fake::default();
        let g = guard(12, 5).wait(&mut Script(vec![Some(4.25)], 0), &mut s);
        let Gate::Aborted {
            load1,
            waited,
            reason,
        } = &g
        else {
            panic!("{g:?}")
        };
        assert_eq!(*load1, Some(4.25));
        assert_eq!(*waited, Duration::from_secs(12));
        assert!(
            reason.contains("4.25") && reason.contains("12 s"),
            "{reason}"
        );
        // The last sleep is shortened to the remaining wait.
        let secs: Vec<u64> = s.0.iter().map(Duration::as_secs).collect();
        assert_eq!(secs, vec![5, 5, 2]);
        assert_eq!(g.to_json()["mode"], "aborted");
    }

    #[test]
    fn zero_wait_and_unreadable_load_abort() {
        let mut s = Fake::default();
        let g = guard(0, 5).wait(&mut Script(vec![Some(1.0)], 0), &mut s);
        assert!(matches!(g, Gate::Aborted { load1: Some(_), .. }));
        assert_eq!(s.0.len(), 0);
        let g = guard(600, 5).wait(&mut Script(vec![None], 0), &mut s);
        assert!(matches!(g, Gate::Aborted { load1: None, .. }));
    }

    #[test]
    fn disabled_guard_never_waits() {
        let mut s = Fake::default();
        let g = Guard {
            enabled: false,
            ..guard(600, 5)
        };
        let gate = g.wait(&mut Script(vec![Some(40.0)], 0), &mut s);
        assert_eq!(gate, Gate::Disabled { load1: Some(40.0) });
        assert_eq!(s.0.len(), 0);
        assert_eq!(gate.to_json()["mode"], "disabled");
        assert_eq!(g.to_json()["enabled"], false);
        assert!(ProcLoad.load1().is_some());
        RealSleep.sleep(Duration::from_millis(1));
    }
}
