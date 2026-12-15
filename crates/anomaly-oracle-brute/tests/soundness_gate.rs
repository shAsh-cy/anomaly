//! Soundness gate wiring and oracle self-checks.
//!
//! The `gate_*` tests run the real checker (`anomaly_core::check`) against
//! the oracle on each enumeration preset and on random histories. Run with
//! `cargo test --release -p anomaly-oracle-brute --test soundness_gate -- --ignored --nocapture`.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::io::History;
use anomaly_history::io::{Limits, read_history};
use anomaly_oracle_brute::syntax::{SyntaxBounds, for_each_history, signature, syntax_gate};
use anomaly_oracle_brute::{
    Bounds, Enumerator, Model, OracleLimits, OracleVerdict, RandomParams, decide_model,
    random_history, soundness_run,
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

/// Threads for the syntactic gate: `ANOMALY_GATE_THREADS`, default 2.
fn threads() -> usize {
    std::env::var("ANOMALY_GATE_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2)
}

/// The syntactic set of each named bound, with the oracle on every model
/// the checker rules out; zero violations.
fn gate_syntax(names: &[&str]) {
    let limits = OracleLimits::default();
    for name in names {
        let b = SyntaxBounds::preset(name).expect("bounds");
        let t = std::time::Instant::now();
        let st = syntax_gate(&b, core_checker, &NAMES, &limits, threads(), false);
        eprintln!(
            "syntactic {name}: {} skeletons, {} histories, {:.1} s",
            st.skeletons,
            st.histories,
            t.elapsed().as_secs_f64()
        );
        for m in &st.models {
            eprintln!(
                "{} checker={} oracle={} too_large={} violations={}",
                m.model,
                m.checker_inconsistent,
                m.oracle_inconsistent,
                m.oracle_too_large,
                m.violations
            );
        }
        for v in &st.kept {
            eprintln!("violation under {}:\n{}", v.model, v.jsonl);
        }
        assert_eq!(st.violations(), 0, "{name}");
    }
}

#[test]
#[ignore = "syntactic soundness gate; run with --ignored --release"]
fn gate_syntax_bounded() {
    gate_syntax(&["syn2x2s", "syn3x1s"]);
}

#[test]
#[ignore = "syntactic soundness gate; run with --ignored --release"]
fn gate_syntax_wide() {
    gate_syntax(&["syn2x3t4s", "syn3x2t4"]);
}

/// Per model: the checker's verdict and the oracle's.
fn verdicts(h: &History) -> Vec<(bool, OracleVerdict)> {
    let said = core_checker(h);
    Model::ALL
        .iter()
        .map(|m| {
            let bad = said.iter().any(|(n, b)| n == m.name() && *b);
            (bad, decide_model(h, *m, &OracleLimits::default()))
        })
        .collect()
}

fn parse(text: &str) -> History {
    read_history(text, &Limits::default()).expect("history")
}

/// Rows 1 and 2 swapped, each keeping its weight (`wbit` equals the id):
/// a renaming of rows. The signature renames rows but prints weights as
/// they are, so both labellings are looked up.
fn swap_rows(h: &History) -> History {
    use anomaly_history::Mop;
    let sw = |x: u64| match x {
        1 => 2,
        2 => 1,
        x => x,
    };
    let mut g = h.clone();
    for m in g.ops.iter_mut().flat_map(|o| o.txn.iter_mut()) {
        match m {
            Mop::Ins { id, wbit, .. } | Mop::Ups { id, wbit, .. } => {
                *id = sw(*id);
                *wbit = u32::try_from(sw(u64::from(*wbit))).unwrap_or(0);
            }
            Mop::R { id, .. } | Mop::Ap { id, .. } | Mop::Mv { id, .. } | Mop::Del { id, .. } => {
                *id = sw(*id);
            }
            Mop::Pr { .. } | Mop::Agg { .. } => {}
        }
    }
    g
}

/// The committed fuzzing P0s, reduced to the bounds of `syn2x2`, keep
/// their verdicts (checker and oracle, every model) and lie in the
/// syntactic set up to renaming. Reductions: one table; rows renamed to 1
/// and 2 with `wbit` equal to the id and `grp` 0; `attr` 0 (no predicate
/// reads); transactions and micro-operations that do not take part
/// removed; `lock` cleared; unknown results of `ok` transactions replaced
/// by a result consistent with the trace that shows the bug; processes
/// and sessions made distinct.
#[test]
#[ignore = "walks the syntactic set; run with --ignored --release"]
fn syntax_set_contains_the_fuzzing_p0s() {
    let cases = [
        (
            include_str!("../../../fuzz/regressions/p0-uncommitted-insert-lifecycle.jsonl"),
            include_str!("data/p0-uncommitted-insert-reduced.jsonl"),
        ),
        (
            include_str!("../../../fuzz/regressions/p0-info-insert-lifecycle.jsonl"),
            include_str!("data/p0-info-insert-reduced.jsonl"),
        ),
        (
            include_str!("../../../fuzz/regressions/p0-upsert-chain-read-uncommitted.jsonl"),
            include_str!("data/p0-upsert-chain-reduced.jsonl"),
        ),
    ];
    let mut wanted = Vec::new();
    for (orig, reduced) in cases {
        let (o, r) = (parse(orig), parse(reduced));
        assert_eq!(verdicts(&o), verdicts(&r), "{reduced}");
        // The bug shape: consistent at read-uncommitted only.
        let v = verdicts(&r);
        assert_eq!(v[0].1, OracleVerdict::Consistent);
        assert!(v[1..].iter().all(|x| x.1 == OracleVerdict::Inconsistent));
        wanted.push((signature(&r), signature(&swap_rows(&r))));
    }
    let b = SyntaxBounds::preset("syn2x2").expect("bounds");
    let mut found = vec![false; wanted.len()];
    for_each_history(&b, &mut |h| {
        let txns = h
            .ops
            .iter()
            .filter(|o| o.kind == anomaly_history::OpType::Invoke)
            .count();
        if txns != 2 {
            return;
        }
        let s = signature(h);
        for (f, w) in found.iter_mut().zip(&wanted) {
            *f |= s == w.0 || s == w.1;
        }
    });
    assert_eq!(found, vec![true; wanted.len()]);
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
