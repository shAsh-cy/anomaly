//! `anomaly enumerate`: the brute-force soundness comparison of
//! `anomaly-core` against `anomaly-oracle-brute` on enumerated or random
//! histories, with counts per model and per workload family.

use anomaly_core::check::{CheckOptions, check};
use anomaly_history::io::History;
use anomaly_history::{Family, Verdict};
use anomaly_oracle_brute::{
    Bounds, Enumerator, OracleLimits, RandomParams, random_history, soundness_run,
};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// Models compared, weakest first.
pub const MODELS: [&str; 8] = [
    "read-uncommitted",
    "read-committed",
    "repeatable-read",
    "snapshot-isolation",
    "serializable",
    "strong-session-snapshot-isolation",
    "strong-session-serializable",
    "strict-serializable",
];

/// The checker as a soundness-harness callback.
pub fn core_checker(h: &History) -> Vec<(String, bool)> {
    check(h, &CheckOptions::default())
        .models
        .into_iter()
        .map(|m| (m.model, m.verdict == Verdict::Inconsistent))
        .collect()
}

/// Counts for one model.
#[derive(Debug, Default, Clone)]
struct ModelCount {
    checker: u64,
    oracle: u64,
    both: u64,
    too_large: u64,
    violations: u64,
}

/// History-level counts for one family.
#[derive(Debug, Default, Clone)]
struct FamilyCount {
    histories: u64,
    oracle_inconsistent: u64,
    reported: u64,
    violations: u64,
}

/// Aggregated result.
#[derive(Debug, Default)]
pub struct Tally {
    models: Vec<ModelCount>,
    families: BTreeMap<String, FamilyCount>,
    kept: Vec<(String, String)>,
    histories: u64,
}

/// Lowercase family letter.
pub fn family_label(f: Family) -> &'static str {
    match f {
        Family::A => "a",
        Family::B => "b",
        Family::C => "c",
        Family::D => "d",
        Family::E => "e",
    }
}

impl Tally {
    fn add(&mut self, h: History, limits: &OracleLimits) {
        if self.models.is_empty() {
            self.models = vec![ModelCount::default(); MODELS.len()];
        }
        let fam = family_label(h.header.workload).to_string();
        let st = soundness_run(std::iter::once(h), core_checker, &MODELS, limits);
        let f = self.families.entry(fam).or_default();
        f.histories += 1;
        self.histories += 1;
        let (mut oracle_any, mut both_any) = (false, false);
        for (c, m) in self.models.iter_mut().zip(&st.models) {
            c.checker += m.checker_inconsistent;
            c.oracle += m.oracle_inconsistent;
            c.both += m.both_inconsistent;
            c.too_large += m.oracle_too_large;
            c.violations += m.violations;
            f.violations += m.violations;
            oracle_any |= m.oracle_inconsistent > 0;
            both_any |= m.both_inconsistent > 0;
        }
        f.oracle_inconsistent += u64::from(oracle_any);
        f.reported += u64::from(both_any);
        for v in st.kept {
            if self.kept.len() < 5 {
                self.kept.push((v.model, v.jsonl));
            }
        }
    }

    /// Total soundness violations.
    pub fn violations(&self) -> u64 {
        self.models.iter().map(|m| m.violations).sum()
    }

    /// Deterministic JSON (no timings).
    pub fn to_json(&self, source: &Value) -> Value {
        let models: Vec<Value> = MODELS
            .iter()
            .zip(&self.models)
            .map(|(name, c)| {
                json!({"model": name, "checker_inconsistent": c.checker,
                       "oracle_inconsistent": c.oracle, "both_inconsistent": c.both,
                       "oracle_too_large": c.too_large, "violations": c.violations})
            })
            .collect();
        let families: Vec<Value> = self
            .families
            .iter()
            .map(|(k, f)| {
                let completeness =
                    (f.oracle_inconsistent > 0).then(|| ratio(f.reported, f.oracle_inconsistent));
                json!({"family": k, "histories": f.histories,
                       "oracle_inconsistent": f.oracle_inconsistent, "reported": f.reported,
                       "false_positives": f.violations, "completeness": completeness})
            })
            .collect();
        let kept: Vec<Value> = self
            .kept
            .iter()
            .map(|(m, h)| json!({"model": m, "history": h}))
            .collect();
        json!({"source": source, "histories": self.histories, "violations": self.violations(),
               "models": models, "families": families, "kept_violations": kept})
    }
}

/// `a / b` rounded to four decimals.
pub fn ratio(a: u64, b: u64) -> f64 {
    if b == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)] // counts far below 2^52
    let r = a as f64 / b as f64;
    (r * 10_000.0).round() / 10_000.0
}

/// Bounds as name/value pairs.
pub fn bounds_json(b: &Bounds) -> Value {
    json!([
        {"name": "transactions after setup", "value": b.txns},
        {"name": "rows", "value": b.rows},
        {"name": "max micro-operations per transaction", "value": b.max_mops},
        {"name": "attr values", "value": b.attrs.len()},
        {"name": "predicates", "value": b.preds.len()},
        {"name": "operation kinds", "value": b.ops.len()},
        {"name": "outcomes", "value": b.outcomes.len()},
        {"name": "setup transaction", "value": u8::from(b.setup)},
        {"name": "serial layouts", "value": u8::from(b.serial)},
        {"name": "max trace length", "value": b.max_trace},
    ])
}

fn random_json(n: u64, p: &RandomParams) -> Value {
    json!([
        {"name": "histories", "value": n},
        {"name": "max transactions", "value": p.max_txns},
        {"name": "max micro-operations per transaction", "value": p.max_mops},
        {"name": "tables", "value": p.tables},
        {"name": "rows per table", "value": p.rows},
        {"name": "max attr", "value": p.max_attr},
        {"name": "corrupt per mille", "value": p.corrupt},
        {"name": "fail per mille", "value": p.fail},
        {"name": "info per mille", "value": p.info},
        {"name": "missing per mille", "value": p.missing},
    ])
}

/// Run one set: a preset, or `random` histories with seeds `0..random`.
pub fn run_set(preset: &str, random: Option<u64>) -> Result<(Tally, Value)> {
    let limits = OracleLimits::default();
    let mut t = Tally::default();
    let source = if let Some(n) = random {
        let p = RandomParams::default();
        for s in 0..n {
            t.add(random_history(s, &p), &limits);
        }
        json!({"kind": "random", "bounds": random_json(n, &p)})
    } else {
        let Some(b) = Bounds::preset(preset) else {
            bail!("unknown preset {preset:?}; expected tiny, deletes, small or wide");
        };
        let bj = bounds_json(&b);
        for h in Enumerator::new(b) {
            t.add(h, &limits);
        }
        json!({"kind": "preset", "preset": preset, "bounds": bj})
    };
    Ok((t, source))
}

/// `anomaly enumerate`. Exit 1 when a soundness violation is found.
pub fn run(preset: &str, random: Option<u64>, as_json: bool) -> Result<i32> {
    let t0 = Instant::now();
    let (t, source) = run_set(preset, random)?;
    let elapsed = t0.elapsed().as_secs_f64();
    let mut v = t.to_json(&source);
    v["generated_by"] = json!(match random {
        Some(n) => format!("anomaly enumerate --random {n} --json"),
        None => format!("anomaly enumerate --preset {preset} --json"),
    });
    if as_json {
        v["timing"] = json!({"wall_seconds": (elapsed * 1000.0).round() / 1000.0});
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        print!("{}", text(&v));
        println!("wall time: {elapsed:.2} s");
    }
    Ok(i32::from(t.violations() > 0))
}

/// Text summary of the JSON.
pub fn text(v: &Value) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(s, "histories: {}", v["histories"]);
    let _ = writeln!(s, "soundness violations: {}", v["violations"]);
    let _ = writeln!(
        s,
        "{:<36} {:>8} {:>8} {:>8} {:>9} {:>10}",
        "model", "checker", "oracle", "both", "too-large", "violations"
    );
    for m in v["models"].as_array().into_iter().flatten() {
        let _ = writeln!(
            s,
            "{:<36} {:>8} {:>8} {:>8} {:>9} {:>10}",
            m["model"].as_str().unwrap_or(""),
            m["checker_inconsistent"],
            m["oracle_inconsistent"],
            m["both_inconsistent"],
            m["oracle_too_large"],
            m["violations"]
        );
    }
    for f in v["families"].as_array().into_iter().flatten() {
        let _ = writeln!(
            s,
            "family {}: histories {}, oracle inconsistent {}, reported {}, completeness {}",
            f["family"].as_str().unwrap_or(""),
            f["histories"],
            f["oracle_inconsistent"],
            f["reported"],
            f["completeness"]
        );
    }
    for k in v["kept_violations"].as_array().into_iter().flatten() {
        let _ = writeln!(s, "VIOLATION under {}:\n{}", k["model"], k["history"]);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_small_sets() {
        let (t, src) = run_set("deletes", None).unwrap();
        assert!(t.histories > 100);
        let v = t.to_json(&src);
        assert_eq!(v["models"].as_array().unwrap().len(), 8);
        assert!(text(&v).contains("read-committed"));
        let (r, _) = run_set("tiny", Some(50)).unwrap();
        assert_eq!(r.histories, 50);
        assert!(run_set("nope", None).is_err());
        assert!((ratio(1, 3) - 0.3333).abs() < 1e-9);
        assert!(ratio(1, 0).abs() < f64::EPSILON);
        assert_eq!(family_label(Family::E), "e");
    }
}
