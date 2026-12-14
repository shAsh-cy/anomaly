//! Benchmark-friendly run on a synthetic family D history of about 10^5
//! operations. Run with
//! `cargo test --release -p anomaly-core --test bench -- --ignored --nocapture`.
#![allow(
    clippy::unwrap_used,
    clippy::range_plus_one,
    clippy::cast_precision_loss
)]

mod common;

use anomaly_history::rng::SplitMix64;
use anomaly_history::{Family, Mop, OpType};
use common::*;
use std::collections::BTreeMap;
use std::time::Instant;

/// Serial list-append transactions over `keys` keys, with a fraction of
/// reads served from a stale state so the graph has cycles to find.
fn synthetic(seed: u64, txns: usize, keys: u64) -> anomaly_history::io::History {
    let mut g = SplitMix64::new(seed);
    let mut state: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    let mut prev = state.clone();
    let mut b = B::new(Family::D);
    let mut tok = 1;
    for i in 0..txns {
        let mut mops = Vec::new();
        for _ in 0..1 + g.below(4) {
            let k = g.below(keys);
            if g.chance(1, 2) {
                let src = if g.chance(1, 50) { &prev } else { &state };
                mops.push(r(k, src.get(&k).map_or(&[][..], Vec::as_slice)));
            } else {
                mops.push(ap(k, tok));
                tok += 1;
            }
        }
        prev = state.clone();
        for m in &mops {
            if let Mop::Ap { id, tok, .. } = m {
                state.entry(*id).or_default().push(*tok);
            }
        }
        // Reads after own appends must show them: recompute from the
        // transaction's own view.
        let mut view = prev.clone();
        let mops: Vec<Mop> = mops
            .into_iter()
            .map(|m| match m {
                Mop::Ap { id, tok, .. } => {
                    view.entry(id).or_default().push(tok);
                    m
                }
                Mop::R { id, out, .. } => {
                    let own = view.get(&id) != prev.get(&id);
                    if own {
                        r(id, view.get(&id).unwrap())
                    } else {
                        r(id, &out.unwrap())
                    }
                }
                m => m,
            })
            .collect();
        let p = u32::try_from(i % 16).unwrap();
        b.begin(p, &mops).end(p, OpType::Ok, &mops);
    }
    b.history()
}

#[test]
#[ignore = "benchmark; run in release mode"]
fn hundred_thousand_ops() {
    let h = synthetic(7, 50_000, 2_000);
    let t = Instant::now();
    let r = anomaly_core::check(&h, &anomaly_core::CheckOptions::default());
    let el = t.elapsed();
    println!(
        "ops {} txns {} edges {} anomalies {} sccs {} in {:?}",
        r.counts.ops,
        r.counts.txns,
        r.counts.edges,
        r.anomalies.len(),
        r.counts.sccs,
        el
    );
    for s in &r.timings {
        println!("  {:<16} {:>10.3} ms", s.stage, s.nanos as f64 / 1e6);
    }
    assert_eq!(r.counts.ops, 100_000);
}
