//! Each mutation produces, for a recorded seed and a small workload, a
//! white-box anomaly of the kind its name describes; the same seed without
//! the mutation does not. Seeds are recorded in
//! `docs/PLANTED_BUGS_DESIGN.md`.

// Test helpers outside #[test] functions: panics are the intent.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use anomaly_history::io::History;
use anomaly_history::{Family, Mop};
use anomaly_refdb::{GroundTruth, Level, Mutation, Seen};
use anomaly_workload::GenParams;
use common::{
    Graph, K, Spec, aborted_reads, all, any_rw, data, data_rt, duplicate_rows, from_future,
    intermediate_reads, mismatched_rows, stale_in_snapshot,
};

type Detector = fn(&History, &GroundTruth) -> bool;

struct Case {
    mutation: Mutation,
    spec: Spec,
    seed: u64,
    detect: Detector,
}

fn spec(level: Level, family: Family) -> Spec {
    Spec::new(level, family)
}

/// A cycle with exactly one anti-dependency, closed by data edges.
fn g_single(_: &History, gt: &GroundTruth) -> bool {
    Graph::build(gt, false).single_rw(&any_rw, &data).is_some()
}

/// A cycle with one anti-dependency that needs a real-time edge.
fn g_single_realtime(_: &History, gt: &GroundTruth) -> bool {
    Graph::build(gt, true)
        .single_rw(&any_rw, &data_rt)
        .is_some()
}

/// A dependency cycle whose anti-dependencies are all item anti-dependencies.
fn g2_item(_: &History, gt: &GroundTruth) -> bool {
    let g = Graph::build(gt, false);
    g.cyclic(&|k| matches!(k, K::Ww | K::Wr | K::Rw(false)))
}

/// A cycle that needs a predicate anti-dependency.
fn g2_predicate(_: &History, gt: &GroundTruth) -> bool {
    let g = Graph::build(gt, false);
    g.cyclic(&all) && !g.cyclic(&|k| k != K::Rt && k != K::Rw(true))
}

/// Long fork: readers `r1` and `r2` disagree on the order of writers
/// `t1` and `t2`: `t1 -wr-> r1 -rw-> t2 -wr-> r2 -rw-> t1`.
fn long_fork(_: &History, gt: &GroundTruth) -> bool {
    let g = Graph::build(gt, false);
    let has = |a: u32, b: u32, k: K| g.edges.contains(&(a, b, k));
    let rw: Vec<(u32, u32)> = g
        .edges
        .iter()
        .filter(|(_, _, k)| *k == K::Rw(false))
        .map(|(a, b, _)| (*a, *b))
        .collect();
    rw.iter().any(|&(r1, t2)| {
        rw.iter()
            .any(|&(r2, t1)| r1 != r2 && t1 != t2 && has(t1, r1, K::Wr) && has(t2, r2, K::Wr))
    })
}

fn dirty(_: &History, gt: &GroundTruth) -> bool {
    aborted_reads(gt) + intermediate_reads(gt) > 0
}

fn g1a(_: &History, gt: &GroundTruth) -> bool {
    aborted_reads(gt) > 0
}

fn future(_: &History, gt: &GroundTruth) -> bool {
    !from_future(gt).is_empty()
}

fn stale(_: &History, gt: &GroundTruth) -> bool {
    !stale_in_snapshot(gt).is_empty()
}

fn mismatch(h: &History, _: &GroundTruth) -> bool {
    mismatched_rows(h) > 0
}

fn duplicates(_: &History, gt: &GroundTruth) -> bool {
    duplicate_rows(gt) > 0
}

/// A lost update through a locking read: a `FOR UPDATE` read whose
/// overwriter reaches the reader through data edges.
fn locked_lost_update(h: &History, gt: &GroundTruth) -> bool {
    let g = Graph::build(gt, false);
    for (r, t) in gt.txns.iter().enumerate() {
        if !t.committed {
            continue;
        }
        let mops = &h.ops[usize::try_from(t.invoke_index).expect("index")].txn;
        for rd in &t.reads {
            if !matches!(mops[rd.mop], Mop::R { lock: true, .. }) {
                continue;
            }
            for (row, seen) in &rd.versions {
                let Some(order) = gt.order.get(row) else {
                    continue;
                };
                let from = match seen {
                    Seen::Version(tok) => order
                        .iter()
                        .position(|x| x == tok)
                        .map_or(order.len(), |i| i + 1),
                    Seen::Absent => 0,
                };
                let r = u32::try_from(r).expect("txn id");
                if let Some(w) = order.get(from).and_then(|tok| gt.writer(*tok))
                    && w != r
                    && g.edges.contains(&(r, w, K::Rw(false)))
                    && g.reaches(w, r, &data)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn case(mutation: Mutation, spec: Spec, detect: Detector) -> Case {
    let i = Mutation::ALL
        .iter()
        .position(|m| *m == mutation)
        .expect("known");
    Case {
        mutation,
        spec,
        seed: SEEDS[i],
        detect,
    }
}

fn cases() -> Vec<Case> {
    use Level::{
        ReadCommitted as Rc, SerializableSnapshotIsolation as Ssi, SnapshotIsolation as Si,
    };
    use Mutation as M;
    let d6 = |level| Spec {
        processes: 6,
        ..spec(level, Family::D)
    };
    let aborting = |level| Spec {
        abort_permille: 200,
        ..spec(level, Family::D)
    };
    let e = Spec {
        replicas: 2,
        params: GenParams {
            e_base: Family::D,
            ..GenParams::default()
        },
        processes: 6,
        budget: 200,
        ..spec(Si, Family::E)
    };
    let a_locking = Spec {
        processes: 6,
        budget: 300,
        ..spec(Rc, Family::A)
    };
    vec![
        case(M::B1LostUpdate, d6(Si), g_single),
        case(M::B2DirtyRead, aborting(Rc), dirty),
        case(M::B3FracturedCommit, d6(Si), g_single),
        case(M::B4StaleSnapshot, d6(Si), g_single_realtime),
        case(M::B5SsiBlindSpot, d6(Ssi), g2_item),
        case(M::B6AbortLeak, aborting(Rc), g1a),
        case(M::B7ReplicaLongFork, e, long_fork),
        case(M::P1MissingRangeLock, spec(Ssi, Family::A), g2_predicate),
        case(M::P2SnapshotLeakOnScan, spec(Si, Family::A), future),
        case(M::P3DeadIndexEntries, spec(Si, Family::B), stale),
        case(M::P4StaleSecondaryIndex, spec(Si, Family::C), mismatch),
        case(M::P5UpsertRace, spec(Rc, Family::A), duplicates),
        case(M::P6WeakLockingRead, a_locking, locked_lost_update),
        case(M::P7AggregateDrift, spec(Si, Family::A), stale),
    ]
}

/// Recorded seeds, in `Mutation::ALL` order, found by `search_seeds`.
const SEEDS: [u64; 14] = [0, 0, 0, 0, 0, 0, 156, 130, 0, 0, 0, 1, 0, 0];

fn hit(c: &Case, seed: u64, on: bool) -> bool {
    let mut s = c.spec.clone();
    if on {
        s.mutations = vec![c.mutation];
    }
    let (h, gt) = s.run(seed);
    (c.detect)(&h, &gt)
}

#[test]
fn every_mutation_shows_its_anomaly_at_its_seed() {
    for c in cases() {
        assert!(hit(&c, c.seed, true), "{:?} seed {}", c.mutation, c.seed);
        assert!(
            !hit(&c, c.seed, false),
            "{:?} control seed {}",
            c.mutation,
            c.seed
        );
    }
}

/// B7 with slow replicas (a fault profile of the replication link, not a
/// change to the mutation): replicas fall behind, more independent
/// commits are pending at once, and the long fork appears in more runs of
/// family E over A. The control (no mutation) never shows it.
#[test]
fn slow_replicas_make_the_long_fork_frequent() {
    let c = cases()
        .into_iter()
        .find(|c| c.mutation == Mutation::B7ReplicaLongFork)
        .unwrap();
    let count = |permille: u16, on: bool| {
        let mut s = c.spec.clone();
        s.replica_apply_permille = permille;
        s.params.e_base = Family::A;
        if on {
            s.mutations = vec![c.mutation];
        }
        (0..30)
            .filter(|seed| {
                let (h, gt) = s.run(*seed);
                (c.detect)(&h, &gt)
            })
            .count()
    };
    let (fast, slow) = (count(1000, true), count(100, true));
    println!("long fork in 30 seeds: replicas at full speed {fast}, slow {slow}");
    assert!(slow > fast, "slow {slow}, fast {fast}");
    assert_eq!(count(100, false), 0);
}

/// Prints the first seed per mutation that shows the anomaly while the
/// control does not. Run with `--ignored --nocapture`.
#[test]
#[ignore = "seed search, run by hand"]
fn search_seeds() {
    for c in cases() {
        let found = (0..200).find(|s| hit(&c, *s, true) && !hit(&c, *s, false));
        println!("{} {:?}", c.mutation.code(), found);
    }
}
