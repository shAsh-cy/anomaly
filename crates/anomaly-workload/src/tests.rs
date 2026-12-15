use super::*;
use anomaly_history::Pred;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

fn plans(family: Family, seed: u64, params: &GenParams, n: usize) -> (Generator, Vec<TxnPlan>) {
    let mut g = Generator::new(family, seed, params.clone());
    let v = (&mut g).take(n).collect();
    (g, v)
}

pub(crate) fn all_mops(g: &Generator, ps: &[TxnPlan]) -> Vec<Mop> {
    let mut v = g.setup().unwrap_or_default();
    for p in ps {
        v.extend(p.txn.iter().cloned());
    }
    v
}

fn preds(ms: &[Mop]) -> Vec<Pred> {
    ms.iter()
        .filter_map(|m| match m {
            Mop::Pr { pred, .. } | Mop::Agg { pred, .. } => Some(*pred),
            _ => None,
        })
        .collect()
}

/// Checks shared by every family.
pub(crate) fn common(family: Family, g: &Generator, ps: &[TxnPlan]) {
    let ms = all_mops(g, ps);
    let ntab = g.header().tables.len();
    let mut toks = BTreeSet::new();
    // (tbl, id) -> (grp, wbit) and (tbl, grp, wbit) -> id must be functions,
    // with wbit at most 62 (ADR 0013).
    let mut wbit_of: BTreeMap<(u16, u64), (i16, u32)> = BTreeMap::new();
    let mut id_of: BTreeMap<(u16, i16, u32), u64> = BTreeMap::new();
    let mut first_write: BTreeMap<(u16, u64), &Mop> = BTreeMap::new();
    for m in &ms {
        assert!(usize::from(m.tbl()) < ntab);
        if let Some(t) = m.written_token() {
            assert!(toks.insert(t), "token {t} reused");
        }
        if let Mop::Ins {
            tbl, id, wbit, grp, ..
        }
        | Mop::Ups {
            tbl, id, wbit, grp, ..
        } = m
        {
            assert!(*wbit <= anomaly_history::MAX_WBIT, "{m:?}");
            let gw = (*grp, *wbit);
            assert_eq!(*wbit_of.entry((*tbl, *id)).or_insert(gw), gw);
            assert_eq!(*id_of.entry((*tbl, *grp, *wbit)).or_insert(*id), *id);
        }
        if let Mop::Agg { pred, .. } = m {
            assert!(pred.grp.is_some(), "aggregate without grp: {m:?}");
        }
        if let Mop::Ins { tbl, id, .. }
        | Mop::Ups { tbl, id, .. }
        | Mop::Ap { tbl, id, .. }
        | Mop::Mv { tbl, id, .. }
        | Mop::Del { tbl, id, .. } = m
        {
            first_write.entry((*tbl, *id)).or_insert(m);
        }
    }
    for m in first_write.values() {
        assert!(matches!(m, Mop::Ins { .. } | Mop::Ups { .. }), "{m:?}");
    }
    for p in ps {
        assert!((1..=6).contains(&p.txn.len()));
        assert_eq!(p.session_hint, None);
        assert_eq!(p.endpoint.is_some(), family == Family::E);
    }
}

/// `attr` per row: every `mv` sets one value, at least the insert value.
pub(crate) fn monotone(ms: &[Mop]) {
    let mut ins: BTreeMap<(u16, u64), i64> = BTreeMap::new();
    let mut mv: BTreeMap<(u16, u64), i64> = BTreeMap::new();
    for m in ms {
        match m {
            Mop::Ins { tbl, id, attr, .. } | Mop::Ups { tbl, id, attr, .. } => {
                assert_eq!(*ins.entry((*tbl, *id)).or_insert(*attr), *attr);
            }
            Mop::Mv { tbl, id, attr, .. } => {
                assert_eq!(*mv.entry((*tbl, *id)).or_insert(*attr), *attr);
                assert!(ins[&(*tbl, *id)] <= *attr);
            }
            _ => {}
        }
    }
}

#[test]
fn header_and_names() {
    let ga = Generator::new(Family::A, 3, GenParams::default());
    let hdr = ga.header();
    assert_eq!(hdr.tables, ["anomaly_a0", "anomaly_a0_ix"]);
    assert_eq!(hdr.indexed, ["anomaly_a0_ix"]);
    assert_eq!(hdr.seed, 3);
    assert_eq!(hdr.workload, Family::A);
    assert!(ga.setup().is_none());
    let gd = Generator::new(Family::D, 3, GenParams::default());
    assert_eq!(gd.header().tables, ["anomaly_d0"]);
    assert_eq!(gd.header().indexed, Vec::<String>::new());
    let params = GenParams {
        table_pairs: 2,
        ..GenParams::default()
    };
    let gc = Generator::new(Family::C, 1, params);
    assert_eq!(gc.header().tables.len(), 4);
    assert_eq!(gc.header().indexed, ["anomaly_c0_ix", "anomaly_c1_ix"]);
}

#[test]
fn clamping() {
    let p = GenParams {
        table_pairs: 0,
        hot_keys: 0,
        writes_per_key: 0,
        max_mops: 40,
        attr_max: -3,
        groups: -2,
        b_rows: 1000,
        replicas: 0,
        e_base: Family::C,
    };
    let c = p.clone().clamped(Family::B);
    assert_eq!(c.table_pairs, 1);
    assert_eq!(c.hot_keys, 1);
    assert_eq!(c.max_mops, 6);
    assert_eq!(c.attr_max, 1);
    assert_eq!(c.groups, 0);
    assert_eq!(c.b_rows, 32);
    assert_eq!(c.e_base, Family::A);
    let g = Generator::new(Family::B, 9, p);
    assert_eq!(g.setup().map(|s| s.len()), Some(64));
    assert_eq!(g.params().b_rows, 32);
}

#[test]
fn family_b_setup_covers_every_row() {
    let (g, ps) = plans(Family::B, 5, &GenParams::default(), 300);
    let setup = g.setup().unwrap();
    let ins: BTreeSet<(u16, u64)> = setup.iter().map(|m| (m.tbl(), id_of(m))).collect();
    assert_eq!(ins.len(), setup.len());
    for p in &ps {
        for m in &p.txn {
            assert!(matches!(
                m,
                Mop::Ap { .. } | Mop::Mv { .. } | Mop::Del { .. } | Mop::Pr { .. }
            ));
            if m.written_token().is_some() {
                assert!(ins.contains(&(m.tbl(), id_of(m))));
            }
        }
    }
    assert!(
        preds(&all_mops(&g, &ps))
            .iter()
            .all(|p| p.lo.is_none() && p.hi.is_some())
    );
}

fn id_of(m: &Mop) -> u64 {
    match m {
        Mop::R { id, .. }
        | Mop::Ap { id, .. }
        | Mop::Mv { id, .. }
        | Mop::Ins { id, .. }
        | Mop::Del { id, .. }
        | Mop::Ups { id, .. } => *id,
        Mop::Pr { .. } | Mop::Agg { .. } => 0,
    }
}

#[test]
fn rotation_retires_keys() {
    let p = GenParams {
        hot_keys: 2,
        writes_per_key: 2,
        ..GenParams::default()
    };
    let (g, ps) = plans(Family::D, 11, &p, 200);
    let ms = all_mops(&g, &ps);
    let mut writes: BTreeMap<u64, u32> = BTreeMap::new();
    for m in &ms {
        if m.written_token().is_some() {
            *writes.entry(id_of(m)).or_default() += 1;
        }
    }
    assert!(writes.len() > 20, "keys rotate");
    assert!(writes.values().all(|w| *w <= 2));
}

#[test]
fn family_e_routes_only_read_only_to_replicas() {
    let (_, ps) = plans(Family::E, 2, &GenParams::default(), 400);
    let mut seen = BTreeSet::new();
    for p in &ps {
        let e = p.endpoint.clone().unwrap();
        if e.starts_with(REPLICA_PREFIX) {
            assert!(p.txn.iter().all(|m| m.written_token().is_none()));
            assert!(
                p.txn
                    .iter()
                    .all(|m| !matches!(m, Mop::R { lock: true, .. } | Mop::Pr { lock: true, .. }))
            );
        }
        seen.insert(e);
    }
    let want: BTreeSet<String> = ["primary", "pooler", "replica-0", "replica-1"]
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(seen, want);
    let d = GenParams {
        e_base: Family::D,
        ..GenParams::default()
    };
    let g = Generator::new(Family::E, 2, d);
    assert_eq!(g.header().tables, ["anomaly_e0"]);
}

#[test]
fn groups_reach_predicates() {
    let p = GenParams {
        groups: 3,
        ..GenParams::default()
    };
    let (g, ps) = plans(Family::A, 4, &p, 300);
    let ms = all_mops(&g, &ps);
    assert!(preds(&ms).iter().any(|p| p.grp.is_some()));
    assert!(
        ms.iter()
            .any(|m| matches!(m, Mop::Ins { grp, .. } if *grp > 0))
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn deterministic_per_seed(seed in any::<u64>(), fam in 0usize..5) {
        let f = [Family::A, Family::B, Family::C, Family::D, Family::E][fam];
        let (g1, a) = plans(f, seed, &GenParams::default(), 60);
        let (g2, b) = plans(f, seed, &GenParams::default(), 60);
        prop_assert_eq!(a, b);
        prop_assert_eq!(g1.setup(), g2.setup());
        prop_assert_eq!(g1.header(), g2.header());
    }

    #[test]
    fn family_invariants(seed in any::<u64>(), fam in 0usize..5, mops in 1u8..7, groups in 0i16..4) {
        let f = [Family::A, Family::B, Family::C, Family::D, Family::E][fam];
        let p = GenParams { max_mops: mops, groups, ..GenParams::default() };
        let (g, ps) = plans(f, seed, &p, 150);
        common(f, &g, &ps);
        prop_assert!(ps.iter().all(|t| t.txn.len() <= usize::from(mops)));
        let ms = all_mops(&g, &ps);
        let pr = preds(&ms);
        match f {
            Family::A | Family::E => {
                monotone(&ms);
                prop_assert!(pr.iter().all(|p| p.lo.is_some() && p.hi.is_none()));
                prop_assert!(!ms.iter().any(|m| matches!(m, Mop::Del { .. })), "no deletes");
            }
            Family::B => {
                monotone(&ms);
                prop_assert!(pr.iter().all(|p| p.lo.is_none() && p.hi.is_some()));
            }
            Family::C => {
                prop_assert!(pr.iter().all(|p| p.lo.is_some() && p.hi.is_some() && p.lo <= p.hi));
            }
            Family::D => {
                prop_assert!(ms.iter().all(|m| matches!(m, Mop::R { lock: false, .. } | Mop::Ap { .. } | Mop::Ins { .. })), "list-append only");
                prop_assert!(ms.iter().all(|m| m.tbl() == 0));
            }
        }
    }
}

#[test]
fn long_runs_rotate_groups_instead_of_exceeding_63_weights() {
    for (family, groups) in [(Family::D, 0), (Family::A, 3), (Family::C, 0)] {
        let p = GenParams {
            groups,
            ..GenParams::default()
        };
        let mut g = Generator::new(family, 5, p);
        let mut per_group: BTreeMap<(u16, i16), BTreeSet<u32>> = BTreeMap::new();
        for _ in 0..6000 {
            for m in g.next_plan().txn {
                if let Mop::Ins { tbl, grp, wbit, .. } | Mop::Ups { tbl, grp, wbit, .. } = m {
                    assert!(wbit <= anomaly_history::MAX_WBIT);
                    per_group.entry((tbl, grp)).or_default().insert(wbit);
                }
            }
        }
        assert!(per_group.values().all(|w| w.len() <= 63));
        assert!(
            per_group.len() > 3,
            "{family:?}: {} groups",
            per_group.len()
        );
    }
}
