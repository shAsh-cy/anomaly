//! Injectable clock and the search budget.
//!
//! `std::time::Instant` panics on `wasm32-unknown-unknown`, so the checker
//! never calls it directly: time comes from a [`Clock`] in the options. The
//! native default reads a monotonic clock; the WASM build passes none, and
//! then every stage timing is 0 and only `step_budget` limits the search.

/// A monotonic clock returning nanoseconds since an arbitrary origin.
#[derive(Debug, Clone, Copy)]
pub struct Clock(pub fn() -> u64);

impl PartialEq for Clock {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

impl Eq for Clock {}

impl Clock {
    /// The native monotonic clock, or `None` on `wasm32`.
    pub fn native() -> Option<Clock> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Some(Clock(native_nanos))
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_nanos() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    let origin = ORIGIN.get_or_init(Instant::now);
    u64::try_from(origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Steps between two clock reads during the search.
const CLOCK_EVERY: u64 = 4096;

/// Cycle-search budget: a step count and an optional wall-time limit.
#[derive(Debug)]
pub(crate) struct Budget {
    clock: Option<Clock>,
    deadline: Option<u64>,
    steps_left: Option<u64>,
    since_clock: u64,
    exhausted: bool,
}

impl Budget {
    pub(crate) fn new(clock: Option<Clock>, budget_ms: Option<u64>, steps: Option<u64>) -> Self {
        let deadline = match (clock, budget_ms) {
            (Some(c), Some(ms)) => Some((c.0)().saturating_add(ms.saturating_mul(1_000_000))),
            _ => None,
        };
        Budget {
            clock,
            deadline,
            steps_left: steps,
            since_clock: 0,
            exhausted: false,
        }
    }

    /// Spend `n` steps; returns false once the budget is gone.
    pub(crate) fn spend(&mut self, n: u64) -> bool {
        if self.exhausted {
            return false;
        }
        if let Some(left) = self.steps_left.as_mut() {
            if *left < n {
                *left = 0;
                self.exhausted = true;
                return false;
            }
            *left -= n;
        }
        self.since_clock += n;
        if self.since_clock >= CLOCK_EVERY {
            self.since_clock = 0;
            if let (Some(c), Some(d)) = (self.clock, self.deadline)
                && (c.0)() >= d
            {
                self.exhausted = true;
                return false;
            }
        }
        true
    }

    pub(crate) fn exhausted(&self) -> bool {
        self.exhausted
    }
}

/// Records named stage timings with the optional clock.
#[derive(Debug)]
pub(crate) struct Timer {
    clock: Option<Clock>,
    last: u64,
    pub(crate) stages: Vec<(&'static str, u64)>,
}

impl Timer {
    pub(crate) fn new(clock: Option<Clock>) -> Self {
        let last = clock.map_or(0, |c| (c.0)());
        Timer {
            clock,
            last,
            stages: Vec::new(),
        }
    }

    /// Close the current stage under `name`.
    pub(crate) fn lap(&mut self, name: &'static str) {
        let now = self.clock.map_or(0, |c| (c.0)());
        self.stages.push((name, now.saturating_sub(self.last)));
        self.last = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frozen() -> u64 {
        5
    }

    #[test]
    fn steps_run_out() {
        let mut b = Budget::new(None, None, Some(3));
        assert!(b.spend(2));
        assert!(!b.spend(2));
        assert!(b.exhausted());
        assert!(!b.spend(1));
        let mut u = Budget::new(None, Some(1), None);
        assert!(u.spend(1_000_000));
    }

    #[test]
    fn deadline_with_clock() {
        let mut b = Budget::new(Some(Clock(frozen)), Some(0), None);
        assert!(!b.spend(CLOCK_EVERY));
        let mut t = Timer::new(Some(Clock(frozen)));
        t.lap("a");
        assert_eq!(t.stages, vec![("a", 0)]);
        assert_eq!(Clock(frozen), Clock(frozen));
        assert!(Clock::native().is_some());
    }
}
