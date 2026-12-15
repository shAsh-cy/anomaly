//! Drivers: a seeded scheduler ([`run`]) and exhaustive exploration
//! ([`explore`]).

use crate::config::{ClientTxn, EngineConfig};
use crate::engine::{Action, Engine, Fate};
use crate::truth::GroundTruth;
use anomaly_history::Mop;
use anomaly_history::io::History;
use anomaly_history::rng::SplitMix64;

/// Run `plans` on `processes` concurrent client slots until `op_budget`
/// transactions have been started and all of them have finished.
///
/// The scheduler is seeded with `config.seed`: at each step it picks
/// uniformly among the enabled actions (client steps and replica applies).
/// During a deadlock it aborts the youngest transaction on a cycle. At a
/// commit step it rolls back with probability `abort_permille` and loses
/// the acknowledgement with probability `info_permille`.
pub fn run(
    config: &EngineConfig,
    plans: impl IntoIterator<Item = ClientTxn>,
    processes: u32,
    op_budget: u64,
) -> (History, GroundTruth) {
    run_with_setup(config, None, plans, processes, op_budget)
}

/// Like [`run`], but first runs `setup` alone on slot 0 and lets every
/// replica apply it (family B pre-inserts its rows this way). The setup
/// transaction is not counted in `op_budget`.
pub fn run_with_setup(
    config: &EngineConfig,
    setup: Option<Vec<Mop>>,
    plans: impl IntoIterator<Item = ClientTxn>,
    processes: u32,
    op_budget: u64,
) -> (History, GroundTruth) {
    let slots = usize::try_from(processes.max(1)).unwrap_or(1);
    let mut eng = Engine::new(config, slots);
    let mut rng = SplitMix64::new(config.seed);
    if let Some(s) = setup {
        eng.push(0, ClientTxn::new(s));
        while !eng.idle(0) {
            eng.apply(Action::Step {
                slot: 0,
                fate: Fate::Commit,
            });
        }
        for r in 0..config.replicas {
            eng.apply(Action::Apply { replica: r, seq: 0 });
        }
    }
    let mut plans = plans.into_iter();
    let mut started = 0u64;
    loop {
        for slot in 0..slots {
            if started < op_budget
                && eng.idle(slot)
                && let Some(p) = plans.next()
            {
                eng.push(slot, p);
                started += 1;
            }
        }
        let mut acts = eng.enabled();
        if config.replica_apply_permille < 1000
            && acts.iter().any(|a| matches!(a, Action::Apply { .. }))
            && !rng.chance(u64::from(config.replica_apply_permille), 1000)
        {
            // A slow replication link: no replica applies at this step.
            acts.retain(|a| !matches!(a, Action::Apply { .. }));
        }
        let Some(a) = choose(&acts, &mut rng) else {
            break;
        };
        eng.apply(with_fate(&eng, a, config, &mut rng));
    }
    eng.snapshot()
}

fn choose(acts: &[Action], rng: &mut SplitMix64) -> Option<Action> {
    if let Some(Action::Victim(_)) = acts.first() {
        return acts
            .iter()
            .max_by_key(|a| match a {
                Action::Victim(t) => *t,
                _ => 0,
            })
            .copied();
    }
    let i = usize::try_from(rng.below(acts.len() as u64)).ok()?;
    acts.get(i).copied()
}

fn with_fate(eng: &Engine, a: Action, cfg: &EngineConfig, rng: &mut SplitMix64) -> Action {
    match a {
        Action::Step { slot, .. } if eng.at_commit(slot) => {
            let fate = if rng.chance(u64::from(cfg.abort_permille), 1000) {
                Fate::ClientAbort
            } else if rng.chance(u64::from(cfg.info_permille), 1000) {
                Fate::AckLost
            } else {
                Fate::Commit
            };
            Action::Step { slot, fate }
        }
        other => other,
    }
}

/// Choices [`explore_with`] branches on besides interleavings and
/// deadlock victims.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExploreOptions {
    /// At every commit step, also try a client rollback (`fail`, error
    /// `client-abort`). With [`EngineConfig::dirty_writes`] at
    /// read-uncommitted this reaches executions where the writer under a
    /// dirty write, or the dirty writer itself, rolls back.
    pub client_aborts: bool,
}

/// Visit every execution of `programs` (one list of transactions per
/// client slot, all on the primary) at micro-operation granularity: every
/// interleaving of steps, and every choice of deadlock victim. Replicas,
/// client aborts and lost acknowledgements are disabled. Depth-first over
/// cloned engine states with an explicit stack. Returns the number of
/// executions visited.
pub fn explore(
    config: &EngineConfig,
    programs: &[Vec<Vec<Mop>>],
    visit: impl FnMut(&History, &GroundTruth),
) -> u64 {
    explore_with(config, programs, ExploreOptions::default(), visit)
}

/// [`explore`] with options: with `client_aborts`, every commit step is
/// tried both as a commit and as a client rollback.
pub fn explore_with(
    config: &EngineConfig,
    programs: &[Vec<Vec<Mop>>],
    opts: ExploreOptions,
    mut visit: impl FnMut(&History, &GroundTruth),
) -> u64 {
    let mut cfg = config.clone();
    cfg.replicas = 0;
    cfg.abort_permille = 0;
    cfg.info_permille = 0;
    let mut root = Engine::new(&cfg, programs.len());
    for (slot, txns) in programs.iter().enumerate() {
        for t in txns {
            root.push(slot, ClientTxn::new(t.clone()));
        }
    }
    let mut stack = vec![root];
    let mut executions = 0u64;
    while let Some(e) = stack.pop() {
        let acts = e.enabled();
        if acts.is_empty() {
            let (h, gt) = e.snapshot();
            visit(&h, &gt);
            executions += 1;
            continue;
        }
        for a in acts.iter().rev() {
            if opts.client_aborts
                && let Action::Step { slot, .. } = *a
                && e.at_commit(slot)
            {
                let mut child = e.clone();
                child.apply(Action::Step {
                    slot,
                    fate: Fate::ClientAbort,
                });
                stack.push(child);
            }
            let mut child = e.clone();
            child.apply(*a);
            stack.push(child);
        }
    }
    executions
}
