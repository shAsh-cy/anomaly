//! The skew profile: shape, family invariants, the 63-row group limit,
//! determinism, and the default profile left unchanged.

use crate::skew::{SPLIT, TOP};
use crate::tests::{all_mops, common, monotone};
use crate::{GenParams, Generator, Profile, TxnPlan};
use anomaly_history::{Family, Mop, Pred};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

fn skew(family: Family, seed: u64, n: usize) -> (Generator, Vec<TxnPlan>) {
    let mut g = Generator::with_profile(family, seed, GenParams::default(), Profile::Skew)
        .expect("A and C have the skew profile");
    let v = (&mut g).take(n).collect();
    (g, v)
}

fn high(a: i64) -> bool {
    (SPLIT..=TOP).contains(&a)
}

/// Whether every value `pred` matches lies in the high band (`Some(true)`),
/// in the low band (`Some(false)`), or in both (`None`).
fn band(p: &Pred) -> Option<bool> {
    let lo = p.lo.unwrap_or(i64::MIN);
    let hi = p.hi.unwrap_or(i64::MAX);
    if lo >= SPLIT {
        Some(true)
    } else if hi < SPLIT {
        Some(false)
    } else {
        None
    }
}

/// Reads first, then writes into the band the reads did not cover, on
/// one table and one group.
fn shape(family: Family, p: &TxnPlan, grp_of: &BTreeMap<(u16, u64), i16>) {
    let n = p.txn.len();
    assert!((2..=4).contains(&n), "{p:?}");
    let reads: Vec<Pred> = p
        .txn
        .iter()
        .filter_map(|m| match m {
            Mop::Pr { pred, lock, .. } => {
                assert!(!lock);
                Some(*pred)
            }
            Mop::Agg { pred, .. } => Some(*pred),
            _ => None,
        })
        .collect();
    assert!((1..=2).contains(&reads.len()), "{p:?}");
    assert!(
        p.txn[..reads.len()]
            .iter()
            .all(|m| m.written_token().is_none())
    );
    assert!(reads.windows(2).all(|w| w[0] == w[1]));
    let pred = reads[0];
    let tbl = p.txn[0].tbl();
    assert!(p.txn.iter().all(|m| m.tbl() == tbl));
    let read_band = band(&pred);
    match family {
        Family::A => assert!(pred.lo.is_some() && pred.hi.is_none()),
        _ => assert!(pred.lo.is_some() && pred.hi.is_some() && read_band.is_some()),
    }
    for m in &p.txn[reads.len()..] {
        let (id, attr, ins) = match m {
            Mop::Ins { id, attr, grp, .. } => {
                assert_eq!(Some(*grp), pred.grp);
                (*id, *attr, true)
            }
            Mop::Mv { id, attr, .. } => (*id, *attr, false),
            other => panic!("unexpected write {other:?}"),
        };
        if !ins {
            assert_eq!(grp_of.get(&(tbl, id)).copied(), pred.grp, "{p:?}");
        }
        // The write lands outside what was read; in family A the reader
        // of the whole group writes the high band.
        match read_band {
            Some(h) => assert_eq!(high(attr), !h, "{p:?}"),
            None => assert!(high(attr), "{p:?}"),
        }
    }
}

#[test]
fn skew_transactions_have_the_designed_shape() {
    for family in [Family::A, Family::C] {
        for seed in 0..20 {
            let (g, ps) = skew(family, seed, 400);
            common(family, &g, &ps);
            let mut grp_of = BTreeMap::new();
            let mut groups = BTreeSet::new();
            let mut dirs = BTreeSet::new();
            for (i, p) in ps.iter().enumerate() {
                for m in &p.txn {
                    if let Mop::Ins { tbl, id, grp, .. } = m {
                        grp_of.insert((*tbl, *id), *grp);
                    }
                }
                shape(family, p, &grp_of);
                if let Mop::Pr { pred, .. } | Mop::Agg { pred, .. } = &p.txn[0] {
                    if i < 40 {
                        groups.insert((p.txn[0].tbl(), pred.grp));
                    }
                    dirs.insert(band(pred));
                }
            }
            if family == Family::A {
                monotone(&all_mops(&g, &ps));
            }
            // Two hot groups per table before any rotation, both
            // directions, moves as well as inserts.
            assert!(groups.len() <= 4, "{groups:?}");
            assert!(dirs.len() >= 2, "{dirs:?}");
            let ms = all_mops(&g, &ps);
            assert!(ms.iter().any(|m| matches!(m, Mop::Mv { .. })));
            assert!(ms.iter().any(|m| matches!(m, Mop::Agg { .. })));
        }
    }
}

#[test]
fn skew_groups_rotate_before_63_rows() {
    for family in [Family::A, Family::C] {
        let (_, ps) = skew(family, 7, 5000);
        let mut per_group: BTreeMap<(u16, i16), BTreeSet<u32>> = BTreeMap::new();
        let mut rows = 0;
        for m in ps.iter().flat_map(|p| &p.txn) {
            if let Mop::Ins { tbl, grp, wbit, .. } = m {
                assert!(per_group.entry((*tbl, *grp)).or_default().insert(*wbit));
                rows += 1;
            }
        }
        assert!(per_group.values().all(|w| w.len() <= 63));
        assert!(per_group.len() * 63 >= rows, "{family:?}");
        assert!(per_group.len() > 8, "{family:?}: no rotation");
    }
}

#[test]
fn skew_is_deterministic_and_labelled() {
    let (g1, a) = skew(Family::C, 42, 300);
    let (g2, b) = skew(Family::C, 42, 300);
    assert_eq!(a, b);
    assert_eq!(g1.header(), g2.header());
    assert_eq!(g1.header().profile.as_deref(), Some("skew"));
    assert_eq!(g1.profile(), Profile::Skew);
    let (_, c) = skew(Family::C, 43, 300);
    assert_ne!(a, c);
    for f in [Family::B, Family::D, Family::E] {
        assert!(Generator::with_profile(f, 1, GenParams::default(), Profile::Skew).is_none());
    }
    assert_eq!(Profile::parse("skew"), Some(Profile::Skew));
    assert_eq!(Profile::parse("random"), Some(Profile::Random));
    assert_eq!(Profile::parse("x"), None);
    assert_eq!(Profile::Skew.label(), "skew");
    assert_eq!(Profile::Random.header_label(), None);
}

/// FNV-1a over the debug rendering of the first plans.
fn digest(g: &mut Generator, n: usize) -> u64 {
    let mut text = String::new();
    for p in g.take(n) {
        writeln!(text, "{p:?}").expect("writing to a String");
    }
    let setup = format!("{:?}", g.setup());
    text.bytes()
        .chain(setup.bytes())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// The default profile is the generator of `Generator::new`, and its
/// output is pinned: a change to these digests changes every default
/// workload and needs a decision.
#[test]
fn random_profile_output_is_unchanged() {
    let mut got = Vec::new();
    for (i, f) in [Family::A, Family::B, Family::C, Family::D, Family::E]
        .into_iter()
        .enumerate()
    {
        let seed = 11 + i as u64;
        let mut a = Generator::new(f, seed, GenParams::default());
        let mut b = Generator::with_profile(f, seed, GenParams::default(), Profile::Random)
            .expect("every family has the random profile");
        assert_eq!(b.header().profile, None);
        let da = digest(&mut a, 500);
        assert_eq!(da, digest(&mut b, 500));
        got.push(da);
    }
    assert_eq!(got, PINNED, "{got:#x?}");
}

const PINNED: [u64; 5] = [
    0x217a_8b8a_f30a_05ca,
    0x5d3d_ef53_405b_2e5f,
    0x16c2_0ac6_6e49_dd48,
    0x7d06_3f82_467d_1117,
    0x1fc2_83f8_5588_02a7,
];
