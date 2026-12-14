//! Soundness gate wiring and oracle self-checks.
//!
//! `checker_is_sound_on_bounded_and_random_histories` runs the real checker
//! (`anomaly_core::check`) against the oracle. It is ignored until the
//! checker lands; run it with
//! `cargo test -p anomaly-oracle-brute --test soundness_gate -- --ignored`.

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::io::History;
use anomaly_oracle_brute::{
    Bounds, Enumerator, OracleLimits, RandomParams, random_history, soundness_run,
};

const NAMES: [&str; 8] = [
    "read-uncommitted",
    "read-committed",
    "repeatable-read",
    "snapshot-isolation",
    "serializable",
    "strong-session-snapshot-isolation",
    "strong-session-serializable",
    "strict-serializable",
];

/// The real checker as a soundness-harness callback.
fn core_checker(h: &History) -> Vec<(String, bool)> {
    let report = check(h, &CheckOptions::default());
    report
        .models
        .into_iter()
        .map(|m| (m.model, m.verdict == Verdict::Inconsistent))
        .collect()
}

#[test]
#[ignore = "switch on when anomaly-core's checker lands"]
fn checker_is_sound_on_bounded_and_random_histories() {
    let limits = OracleLimits::default();
    let p = RandomParams::default();
    let random = (0..20_000u64).map(|s| random_history(s, &p));
    let histories = Enumerator::new(Bounds::tiny())
        .chain(Enumerator::new(Bounds::deletes()))
        .chain(random);
    let st = soundness_run(histories, core_checker, &NAMES, &limits);
    for v in &st.kept {
        eprintln!("violation under {}:\n{}", v.model, v.jsonl);
    }
    assert_eq!(st.violations(), 0, "{st:#?}");
}

#[test]
fn harness_runs_with_the_current_checker() {
    // Whatever the checker currently returns, the harness must run, and a
    // checker that never says "inconsistent" has no violations.
    let limits = OracleLimits::default();
    let some: Vec<History> = Enumerator::new(Bounds::tiny()).take(300).collect();
    let st = soundness_run(some.clone(), |_| Vec::new(), &NAMES, &limits);
    assert_eq!(st.histories, 300);
    assert_eq!(st.violations(), 0);
    let st = soundness_run(some, core_checker, &NAMES, &limits);
    assert_eq!(st.histories, 300);
}
