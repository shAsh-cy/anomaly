//! Summaries for `anomaly differential`: engine history sizes, the
//! totals, category counts and Elle cross-check written to the results
//! file, and the timing printed after a run.

use crate::differential::Checked;
use crate::oracles::ExtStatus;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Target size of engine history `i`: log-uniform in `[min, max]`, from a
/// fixed hash of `i` (splitmix64), so the same index always has the same
/// size.
pub fn target_ops(i: u64, min: u64, max: u64) -> u64 {
    let mut z = i.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // Sizes are far below 2^52, so the casts are exact.
    #[allow(clippy::cast_precision_loss)]
    let (u, lo, hi) = (
        (z >> 11) as f64 / (1u64 << 53) as f64,
        min.max(1) as f64,
        max.max(min).max(1) as f64,
    );
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (lo * (hi / lo).powf(u)).round() as u64;
    n.clamp(min, max.max(min))
}

/// Size distribution of the checked histories.
pub fn size_summary(sorted: &[usize]) -> Value {
    let at = |q: usize| {
        sorted
            .get((sorted.len().saturating_sub(1)) * q / 100)
            .copied()
    };
    json!({"histories": sorted.len(), "min": sorted.first(), "median": at(50),
           "p90": at(90), "max": sorted.last(), "total": sorted.iter().sum::<usize>()})
}

/// Sums of every tally over all rows, per checker.
pub fn totals(rows: &[Value]) -> Value {
    let mut t = json!({});
    for who in ["adya", "elle"] {
        let mut sum: BTreeMap<String, u64> = BTreeMap::new();
        for r in rows {
            for (k, v) in r[who].as_object().into_iter().flatten() {
                *sum.entry(k.clone()).or_default() += v.as_u64().unwrap_or(0);
            }
        }
        t[who] = json!(sum);
    }
    t["comparisons_per_checker"] = json!(
        rows.iter()
            .map(|r| r["histories"].as_u64().unwrap_or(0))
            .sum::<u64>()
    );
    t
}

/// Disagreement counts per checker and category.
pub fn by_category(dis: &[Value]) -> Value {
    let mut m: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for d in dis {
        let who = d["checker"].as_str().unwrap_or("").to_string();
        let cat = d["category"].as_str().unwrap_or("").to_string();
        *m.entry(who).or_default().entry(cat).or_default() += 1;
    }
    json!(m)
}

/// Seconds spent per checker, and the histories Elle took longest on.
pub(crate) fn print_timing(checked: &[Checked]) {
    let sum = |k: usize| checked.iter().map(|c| c.secs[k]).sum::<f64>();
    println!(
        "seconds (sum over histories): anomaly {:.1} adya {:.1} elle {:.1}",
        sum(0),
        sum(1),
        sum(2)
    );
    let mut per: BTreeMap<&str, [f64; 3]> = BTreeMap::new();
    for c in checked {
        let e = per.entry(c.src.label.as_str()).or_default();
        for k in 0..3 {
            e[k] += c.secs[k];
        }
    }
    for (src, t) in &per {
        println!(
            "seconds {src}: anomaly {:.1} adya {:.1} elle {:.1}",
            t[0], t[1], t[2]
        );
    }
    let mut by: Vec<&Checked> = checked.iter().collect();
    by.sort_by(|a, b| b.secs[2].total_cmp(&a.secs[2]));
    for c in by.iter().take(5) {
        println!(
            "slowest elle: {} seed {:?} ops {} elle {:.1} s",
            c.src.label, c.src.seed, c.ops, c.secs[2]
        );
    }
}

/// Derived Elle verdicts against one Elle run per model, on the histories
/// that have both.
pub(crate) fn crosscheck(checked: &[Checked]) -> Value {
    let (mut histories, mut pairs, mut same) = (0u64, 0u64, 0u64);
    let mut differ = Vec::new();
    for c in checked {
        let Some(each) = &c.elle_each else { continue };
        histories += 1;
        for (m, o) in each {
            pairs += 1;
            let derived = c.elle.get(m).map(|d| d.status);
            if derived == Some(o.status) {
                same += 1;
            } else {
                differ.push(
                    json!({"source": c.src.label, "seed": c.src.seed, "model": m,
                    "derived": derived.map(ExtStatus::label), "per_model": o.status.label()}),
                );
            }
        }
    }
    json!({"histories": histories, "pairs": pairs, "same": same, "differ": differ})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_fixed_and_in_range() {
        let s: Vec<u64> = (0..2000).map(|i| target_ops(i, 10, 5000)).collect();
        assert!(s.iter().all(|n| (10..=5000).contains(n)));
        assert!(s.iter().any(|n| *n < 30) && s.iter().any(|n| *n > 3000));
        assert_eq!(target_ops(7, 10, 5000), target_ops(7, 10, 5000));
        assert_eq!(target_ops(3, 5, 5), 5);
        let v = size_summary(&[1, 2, 3]);
        assert_eq!((v["min"].as_u64(), v["max"].as_u64()), (Some(1), Some(3)));
    }
}
