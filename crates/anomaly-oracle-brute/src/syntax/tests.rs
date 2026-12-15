use super::*;

#[test]
fn micro_set_is_small_and_deterministic() {
    let b = SyntaxBounds::preset("micro").unwrap();
    let (skel, hist) = count(&b);
    let mut n = 0u64;
    let mut first = Vec::new();
    for_each_history(&b, &mut |h| {
        n += 1;
        if first.len() < 50 {
            first.push(h.clone());
        }
    });
    assert_eq!(n, hist);
    assert!(skel > 0 && hist > skel, "{skel} {hist}");
    let mut again = Vec::new();
    for_each_history(&b, &mut |h| {
        if again.len() < 50 {
            again.push(h.clone());
        }
    });
    assert_eq!(first, again);
}

/// Results the reduced domains leave out make a history inconsistent with
/// every model: for every skeleton of a bound whose full result space is
/// small, every history over the full space that the reduced listing
/// lacks is `Inconsistent` under all eight models.
fn excluded_check(reduced: &SyntaxBounds) -> (u64, u64) {
    use crate::{Model, OracleLimits, OracleVerdict, decide_model};
    use std::collections::HashSet;
    let full = SyntaxBounds {
        full_results: true,
        ..reduced.clone()
    };
    let sk = Skeletons::new(reduced.clone());
    let reduced = reduced.clone();
    let (mut kept, mut excluded) = (0u64, 0u64);
    sk.for_each(&mut |plan| {
        let mut set = HashSet::new();
        domain::for_each_history(&reduced, plan, &mut |h| {
            set.insert(anomaly_history::io::write_history(h));
        });
        kept += set.len() as u64;
        domain::for_each_history(&full, plan, &mut |h| {
            if set.contains(&anomaly_history::io::write_history(h)) {
                return;
            }
            excluded += 1;
            for m in Model::ALL {
                let v = decide_model(h, m, &OracleLimits::default());
                assert_eq!(
                    v,
                    OracleVerdict::Inconsistent,
                    "{}:\n{}",
                    m.name(),
                    anomaly_history::io::write_history(h)
                );
            }
        });
    });
    (kept, excluded)
}

#[test]
#[ignore = "about 4 s in release; scripts/gate/enumerate.sh bounded"]
fn excluded_results_are_inconsistent_everywhere() {
    // One row, every kind, up to three micro-operations in all.
    let one = SyntaxBounds {
        rows: 1,
        max_trace: 2,
        ..SyntaxBounds::base(2, 2, 3)
    };
    let (kept, excluded) = excluded_check(&one);
    assert!(kept > 0 && excluded > kept, "{kept} {excluded}");
    // Two rows: predicate rows and sums over both.
    let two = SyntaxBounds {
        max_trace: 2,
        ..SyntaxBounds::base(2, 1, 2)
    };
    let (kept, excluded) = excluded_check(&two);
    assert!(kept > 0 && excluded > 0, "{kept} {excluded}");
}

#[test]
fn signature_ignores_renaming_only() {
    use crate::build::{HistoryBuilder, ap, ins, r};
    use anomaly_history::Family;
    let mk = |a: u64, b: u64, t: u64| {
        let mut h = HistoryBuilder::new(Family::D);
        h.concurrent(
            1,
            vec![
                (OpType::Ok, vec![ins(a, t, 0, 0), r(b, &[])]),
                (OpType::Ok, vec![ap(a, t + 1), r(a, &[t, t + 1])]),
            ],
        );
        h.build()
    };
    assert_eq!(signature(&mk(1, 2, 1)), signature(&mk(7, 3, 40)));
    assert_ne!(signature(&mk(1, 2, 1)), signature(&mk(1, 1, 1)));
}
