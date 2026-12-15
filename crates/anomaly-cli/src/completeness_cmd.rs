//! `anomaly completeness`: where the checker misses what the brute-force
//! oracle rules out. For every history and model the oracle rules out and
//! the checker does not, the oracle's witness class and a cause from a
//! fixed list (`anomaly_oracle_brute::completeness`), per gate set, with
//! reference-engine executions (`anomaly_refdb::explore`) kept apart from
//! synthetic histories. Writes deterministic JSON; the generator
//! `scripts/gen/completeness.ts` turns it into
//! `web/public/data/completeness.json` and `docs/theory/COMPLETENESS.md`.

use crate::enumerate_cmd::{MODELS, core_checker};
use anomaly_history::io::{History, write_history};
use anomaly_history::{AggFn, Family, HISTORY_VERSION, Header, Mop, Pred};
use anomaly_oracle_brute::completeness::{Cause, Witness, cause, shape};
use anomaly_oracle_brute::syntax::{SyntaxBounds, for_each_history};
use anomaly_oracle_brute::{
    Bounds, Enumerator, Model, OracleLimits, OracleVerdict, RandomParams, decide_model,
    explainable, random_history,
};
use anomaly_refdb::{EngineConfig, Level, explore};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Every set, in report order.
pub const SETS: [&str; 8] = [
    "tiny", "deletes", "small", "wide", "random", "syn2x2s", "syn3x1s", "refdb",
];

/// Shapes kept per cause.
const SHAPES_PER_CAUSE: usize = 3;

/// Counts for one model.
#[derive(Debug, Default, Clone, Copy)]
struct ModelCount {
    oracle: u64,
    checker_also: u64,
    missed: u64,
    too_large: u64,
}

/// Counts for one set.
#[derive(Debug, Default, Clone)]
struct Tally {
    histories: u64,
    models: [ModelCount; 8],
    /// (model index, witness, cause) -> misses.
    missed: BTreeMap<(usize, Witness, Cause), u64>,
    /// (witness) -> (oracle-inconsistent pairs, missed pairs).
    by_witness: BTreeMap<Witness, (u64, u64)>,
    /// (cause, shape) -> misses.
    shapes: BTreeMap<(Cause, String), u64>,
}

impl Tally {
    fn merge(&mut self, o: Tally) {
        self.histories += o.histories;
        for (a, b) in self.models.iter_mut().zip(o.models) {
            a.oracle += b.oracle;
            a.checker_also += b.checker_also;
            a.missed += b.missed;
            a.too_large += b.too_large;
        }
        for (k, v) in o.missed {
            *self.missed.entry(k).or_default() += v;
        }
        for (k, (a, b)) in o.by_witness {
            let e = self.by_witness.entry(k).or_default();
            e.0 += a;
            e.1 += b;
        }
        for (k, v) in o.shapes {
            *self.shapes.entry(k).or_default() += v;
        }
    }

    fn add(&mut self, h: &History, limits: &OracleLimits) {
        self.histories += 1;
        let said = core_checker(h);
        let flagged = |m: &str| said.iter().any(|(n, b)| *b && n == m);
        let verdicts: Vec<OracleVerdict> = Model::ALL
            .iter()
            .map(|&m| decide_model(h, m, limits))
            .collect();
        let missed: Vec<usize> = (0..MODELS.len())
            .filter(|&i| verdicts[i] == OracleVerdict::Inconsistent && !flagged(MODELS[i]))
            .collect();
        let explain = if missed.is_empty() {
            OracleVerdict::Consistent
        } else {
            explainable(h, limits)
        };
        let witness = Witness::of(&verdicts, explain);
        for (i, v) in verdicts.iter().enumerate() {
            let c = &mut self.models[i];
            match v {
                OracleVerdict::Inconsistent => {
                    c.oracle += 1;
                    if flagged(MODELS[i]) {
                        c.checker_also += 1;
                    }
                }
                OracleVerdict::TooLarge => c.too_large += 1,
                OracleVerdict::Consistent | OracleVerdict::UnknownModel => {}
            }
        }
        let Some(w) = witness else { return };
        let oracle_pairs = inconsistent_count(&verdicts);
        let e = self.by_witness.entry(w).or_default();
        e.0 += oracle_pairs;
        e.1 += missed.len() as u64;
        if missed.is_empty() {
            return;
        }
        let sh = shape(h);
        for i in missed {
            self.models[i].missed += 1;
            let c = cause(h, Model::ALL[i], w, &core_checker);
            *self.missed.entry((i, w, c)).or_default() += 1;
            *self.shapes.entry((c, sh.clone())).or_default() += 1;
        }
    }

    fn to_json(&self, name: &str, source: &str) -> Value {
        let models: Vec<Value> = MODELS
            .iter()
            .zip(&self.models)
            .map(|(m, c)| {
                json!({"model": m, "oracle_inconsistent": c.oracle,
                       "checker_also": c.checker_also, "missed": c.missed,
                       "oracle_too_large": c.too_large})
            })
            .collect();
        let missed: Vec<Value> = self
            .missed
            .iter()
            .map(|((i, w, c), n)| {
                json!({"model": MODELS[*i], "witness": w.name(), "cause": c.name(), "count": n})
            })
            .collect();
        let witness: Vec<Value> = self
            .by_witness
            .iter()
            .map(|(w, (o, m))| json!({"witness": w.name(), "oracle_inconsistent": o, "missed": m}))
            .collect();
        let mut shapes = Vec::new();
        for c in Cause::ALL {
            let mut v: Vec<(&String, u64)> = self
                .shapes
                .iter()
                .filter(|((k, _), _)| *k == c)
                .map(|((_, s), n)| (s, *n))
                .collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            for (s, n) in v.into_iter().take(SHAPES_PER_CAUSE) {
                shapes.push(json!({"cause": c.name(), "shape": s, "count": n}));
            }
        }
        json!({"name": name, "source": source, "histories": self.histories,
               "models": models, "by_witness": witness, "missed": missed, "shapes": shapes})
    }
}

/// Pairs the oracle ruled out among `v`.
fn inconsistent_count(v: &[OracleVerdict]) -> u64 {
    v.iter()
        .filter(|x| **x == OracleVerdict::Inconsistent)
        .count() as u64
}

/// A source of histories: calls its argument with each, in a fixed order.
type Source<'a> = &'a (dyn Fn(&mut dyn FnMut(&History)) + Sync);

/// Run `f` over the histories of `each` on `threads` threads: thread `t`
/// takes the histories whose position is `t` modulo `threads`.
fn parallel(threads: usize, each: Source<'_>) -> Tally {
    let limits = OracleLimits::default();
    let threads = threads.max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                s.spawn(move || {
                    let mut tally = Tally::default();
                    let mut i = 0usize;
                    each(&mut |h| {
                        if i % threads == t {
                            tally.add(h, &limits);
                        }
                        i += 1;
                    });
                    tally
                })
            })
            .collect();
        let mut all = Tally::default();
        for h in handles {
            if let Ok(t) = h.join() {
                all.merge(t);
            }
        }
        all
    })
}

/// The histories of one set.
fn run_set(name: &str, random: u64, threads: usize) -> Result<Tally> {
    if let Some(b) = Bounds::preset(name) {
        return Ok(parallel(threads, &|f| {
            Enumerator::new(b.clone()).for_each(|h| f(&h));
        }));
    }
    if let Some(b) = SyntaxBounds::preset(name) {
        return Ok(parallel(threads, &|f| for_each_history(&b, f)));
    }
    match name {
        "random" => {
            let p = RandomParams::default();
            Ok(parallel(threads, &|f| {
                (0..random).for_each(|s| f(&random_history(s, &p)));
            }))
        }
        "refdb" => {
            let hs = refdb_histories();
            Ok(parallel(threads, &|f| hs.iter().for_each(&mut *f)))
        }
        _ => bail!("unknown set {name:?}; expected one of {}", SETS.join(", ")),
    }
}

/// Distinct histories of every execution of the exploration programs at
/// every level of the reference engine.
fn refdb_histories() -> Vec<History> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for level in Level::ALL {
        let cfg = EngineConfig::new(level, header(), 0);
        for prog in programs() {
            explore(&cfg, &prog, |h, _| {
                if seen.insert(write_history(h)) {
                    out.push(h.clone());
                }
            });
        }
    }
    out
}

/// `anomaly completeness`.
pub fn run(sets: &[String], random: u64, threads: usize) -> Result<i32> {
    let names: Vec<String> = if sets.is_empty() {
        SETS.iter().map(ToString::to_string).collect()
    } else {
        sets.to_vec()
    };
    let mut out = Vec::new();
    let mut totals: BTreeMap<&str, Tally> = BTreeMap::new();
    for name in &names {
        let t0 = Instant::now();
        let t = run_set(name, random, threads)?;
        let source = if name == "refdb" {
            "refdb"
        } else {
            "synthetic"
        };
        eprintln!(
            "completeness: {name}: {} histories, {:.1} s",
            t.histories,
            t0.elapsed().as_secs_f64()
        );
        out.push(t.to_json(name, source));
        totals.entry(source).or_default().merge(t);
    }
    let totals: Vec<Value> = totals
        .iter()
        .map(|(src, t)| t.to_json(&format!("all {src}"), src))
        .collect();
    let limits = OracleLimits::default();
    let witnesses: Vec<&str> = Witness::ALL.iter().map(|w| w.name()).collect();
    let causes: Vec<&str> = Cause::ALL.iter().map(|c| c.name()).collect();
    let v = json!({
        "v": 1,
        "generated_by": format!("anomaly completeness --sets {} --random {random}", names.join(",")),
        "oracle_limits": {"max_completions": limits.max_completions, "max_txns": limits.max_txns},
        "random_histories": random,
        "models": MODELS,
        "witnesses": witnesses,
        "causes": causes,
        "sets": out,
        "totals": totals,
    });
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(0)
}

fn header() -> Header {
    Header {
        v: HISTORY_VERSION,
        workload: Family::A,
        tables: vec!["t0".into(), "t0_ix".into()],
        indexed: vec!["t0_ix".into()],
        target: "unset".into(),
        seed: 0,
        profile: None,
    }
}

/// The programs of `anomaly-refdb`'s exploration tests (3 transactions of
/// 3 micro-operations, 2 rows per table, `attr` 0 to 2), one transaction
/// per client slot.
fn programs() -> Vec<Vec<Vec<Vec<Mop>>>> {
    let ins = |tbl, id, tok, attr| Mop::Ins {
        tbl,
        id,
        tok,
        attr,
        wbit: u32::try_from(id).unwrap_or(0),
        grp: 0,
    };
    let ups = |tbl, id, tok, attr| Mop::Ups {
        tbl,
        id,
        tok,
        attr,
        wbit: u32::try_from(id).unwrap_or(0),
        grp: 0,
        out: None,
    };
    let ap = |tbl, id, tok| Mop::Ap { tbl, id, tok };
    let mv = |tbl, id, tok, attr| Mop::Mv { tbl, id, tok, attr };
    let del = |tbl, id, tok| Mop::Del { tbl, id, tok };
    let r = |tbl, id, lock| Mop::R {
        tbl,
        id,
        lock,
        out: None,
    };
    let (ge, le) = (
        |a| Pred {
            lo: Some(a),
            hi: None,
            grp: None,
        },
        |b| Pred {
            lo: None,
            hi: Some(b),
            grp: None,
        },
    );
    let pr = |tbl, pred| Mop::Pr {
        tbl,
        pred,
        lock: false,
        out: None,
    };
    let sum = |tbl, pred: Pred| Mop::Agg {
        tbl,
        pred: Pred {
            grp: Some(0),
            ..pred
        },
        func: AggFn::Sum,
        out: None,
    };
    let one = |a: Vec<Mop>, b: Vec<Mop>, c: Vec<Mop>| vec![vec![a], vec![b], vec![c]];
    vec![
        one(
            vec![ins(0, 1, 1, 0), ins(0, 2, 2, 0), ap(0, 1, 3)],
            vec![r(0, 1, false), r(0, 2, false), ap(0, 2, 4)],
            vec![r(0, 2, false), r(0, 1, false), ap(0, 1, 5)],
        ),
        one(
            vec![ins(1, 1, 1, 0), ins(1, 2, 2, 1), ap(1, 1, 3)],
            vec![pr(1, ge(1)), mv(1, 1, 4, 2), r(1, 2, false)],
            vec![r(1, 1, false), ap(1, 2, 5), sum(1, ge(1))],
        ),
        one(
            vec![ins(0, 1, 1, 0), ins(0, 2, 2, 1), mv(0, 2, 3, 2)],
            vec![pr(0, le(1)), del(0, 1, 4), ap(0, 2, 5)],
            vec![sum(0, le(1)), ap(0, 1, 6), pr(0, le(1))],
        ),
        one(
            vec![ins(1, 1, 1, 0), r(1, 2, false), pr(1, ge(0))],
            vec![ins(1, 2, 2, 2), r(1, 1, false), sum(1, ge(1))],
            vec![r(1, 1, false), r(1, 2, false), pr(1, ge(1))],
        ),
        one(
            vec![ins(1, 1, 1, 0), r(1, 2, true), ap(1, 1, 2)],
            vec![ups(1, 2, 3, 1), r(1, 1, true), ap(1, 1, 4)],
            vec![ups(1, 2, 5, 1), r(1, 1, false), pr(1, ge(0))],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_set_is_deterministic_across_threads() {
        let a = run_set("deletes", 0, 1)
            .unwrap()
            .to_json("deletes", "synthetic");
        let b = run_set("deletes", 0, 3)
            .unwrap()
            .to_json("deletes", "synthetic");
        assert_eq!(a, b);
        assert!(a["histories"].as_u64().unwrap() > 100);
        assert!(run_set("nope", 0, 1).is_err());
    }
}
