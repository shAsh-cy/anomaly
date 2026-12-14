//! Soundness gate wiring and oracle self-checks.
//!
//! The `gate_*` tests run the real checker (`anomaly_core::check`) against
//! the oracle on each enumeration preset and on random histories. Run with
//! `cargo test --release -p anomaly-oracle-brute --test soundness_gate -- --ignored --nocapture`.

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

/// Run the real checker against the oracle and report.
fn gate(histories: impl Iterator<Item = History>) {
    let limits = OracleLimits::default();
    let st = soundness_run(histories, core_checker, &NAMES, &limits);
    for m in &st.models {
        eprintln!(
            "{} checker={} oracle={} both={} too_large={} violations={}",
            m.model,
            m.checker_inconsistent,
            m.oracle_inconsistent,
            m.both_inconsistent,
            m.oracle_too_large,
            m.violations
        );
    }
    for f in &st.families {
        eprintln!(
            "family {:?} completeness permille {:?}",
            f.family,
            f.completeness_permille()
        );
    }
    for v in &st.kept {
        eprintln!("violation under {}:\n{}", v.model, v.jsonl);
    }
    assert_eq!(st.violations(), 0, "{} histories", st.histories);
}

fn preset(name: &str) -> Enumerator {
    Enumerator::new(Bounds::preset(name).unwrap_or_else(Bounds::tiny))
}

#[test]
#[ignore = "soundness gate against anomaly-core; run with --ignored --release"]
fn gate_tiny() {
    gate(preset("tiny"));
}

#[test]
#[ignore = "soundness gate against anomaly-core; run with --ignored --release"]
fn gate_deletes() {
    gate(preset("deletes"));
}

#[test]
#[ignore = "soundness gate against anomaly-core; run with --ignored --release"]
fn gate_small() {
    gate(preset("small"));
}

#[test]
#[ignore = "soundness gate against anomaly-core; run with --ignored --release"]
fn gate_wide() {
    gate(preset("wide"));
}

#[test]
#[ignore = "soundness gate against anomaly-core; run with --ignored --release"]
fn gate_random() {
    // `make full` sets ANOMALY_RANDOM_COUNT=1000000 (scripts/gate/enumerate.sh).
    let n: u64 = std::env::var("ANOMALY_RANDOM_COUNT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    let p = RandomParams::default();
    gate((0..n).map(|s| random_history(s, &p)));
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
