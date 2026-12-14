//! Properties of the oracle on generated histories.

use anomaly_history::io::{History, write_history};
use anomaly_oracle_brute::{
    Bounds, Enumerator, Model, OracleLimits, OracleVerdict, RandomParams, decide_model,
    random_history,
};
use proptest::prelude::*;

/// Pairs (stronger, weaker): every completion the stronger model accepts,
/// the weaker accepts too, so the verdicts must be monotone.
const IMPLIES: [(Model, Model); 9] = [
    (Model::ReadCommitted, Model::ReadUncommitted),
    (Model::RepeatableRead, Model::ReadCommitted),
    (Model::SnapshotIsolation, Model::ReadCommitted),
    (Model::Serializable, Model::RepeatableRead),
    (Model::Serializable, Model::SnapshotIsolation),
    (
        Model::StrongSessionSnapshotIsolation,
        Model::SnapshotIsolation,
    ),
    (Model::StrongSessionSerializable, Model::Serializable),
    (
        Model::StrongSessionSerializable,
        Model::StrongSessionSnapshotIsolation,
    ),
    (Model::StrictSerializable, Model::StrongSessionSerializable),
];

fn verdicts(h: &History) -> Vec<OracleVerdict> {
    let limits = OracleLimits::default();
    Model::ALL
        .into_iter()
        .map(|m| decide_model(h, m, &limits))
        .collect()
}

fn monotone(h: &History) -> bool {
    let v = verdicts(h);
    let at = |m: Model| v[Model::ALL.iter().position(|x| *x == m).unwrap_or(0)];
    IMPLIES.iter().all(|&(strong, weak)| {
        at(strong) != OracleVerdict::Consistent || at(weak) != OracleVerdict::Inconsistent
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn oracle_verdicts_respect_model_strength(seed in any::<u64>(), corrupt in 0u64..400) {
        let p = RandomParams { corrupt, ..RandomParams::default() };
        let h = random_history(seed, &p);
        prop_assert!(monotone(&h), "{}", write_history(&h));
    }
}

#[test]
fn enumerated_histories_respect_model_strength() {
    for h in Enumerator::new(Bounds::tiny()).step_by(7) {
        assert!(monotone(&h), "{}", write_history(&h));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Uncorrupted, all-`ok` random histories are the results of a serial
    /// execution in invoke order, so they satisfy every model.
    #[test]
    fn serial_executions_satisfy_every_model(seed in any::<u64>()) {
        let p = RandomParams { corrupt: 0, fail: 0, info: 0, missing: 0, ..RandomParams::default() };
        let h = random_history(seed, &p);
        let v = verdicts(&h);
        let clean = h.ops.iter().all(|o| o.kind != anomaly_history::OpType::Fail);
        prop_assert!(!clean || v.iter().all(|x| *x == OracleVerdict::Consistent),
            "{:?}\n{}", v, write_history(&h));
    }
}
