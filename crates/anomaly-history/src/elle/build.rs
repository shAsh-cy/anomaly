//! Events to a family D history, with token assignment.

use super::event::{Atom, EMop, Event};
use crate::header::{Family, HISTORY_VERSION, Header};
use crate::io::History;
use crate::op::{Mop, Op, OpType, Token};
use std::collections::BTreeMap;

/// How list elements become tokens.
enum Tokens {
    /// Every element is a `u64` that names one key only: use it as is.
    Direct,
    /// Intern `(key, element)` pairs to 1, 2, 3, ... in first-appearance order.
    Interned {
        map: BTreeMap<(u64, Atom), Token>,
        next: Token,
    },
}

impl Tokens {
    fn choose(events: &[Event]) -> Self {
        let mut owner: BTreeMap<u64, u64> = BTreeMap::new();
        let mut direct = true;
        for_each_element(events, |key, atom| {
            let v = match atom {
                Atom::Int(i) => u64::try_from(*i).ok(),
                _ => None,
            };
            match v {
                Some(v) if *owner.entry(v).or_insert(key) == key => {}
                _ => direct = false,
            }
        });
        if direct {
            Tokens::Direct
        } else {
            Tokens::Interned {
                map: BTreeMap::new(),
                next: 0,
            }
        }
    }

    fn token(&mut self, key: u64, atom: &Atom) -> Token {
        match self {
            Tokens::Direct => match atom {
                Atom::Int(i) => u64::try_from(*i).unwrap_or_default(),
                // Unreachable: direct mode is chosen only when every element
                // is a u64.
                _ => 0,
            },
            Tokens::Interned { map, next } => {
                *map.entry((key, atom.clone())).or_insert_with(|| {
                    *next = next.saturating_add(1);
                    *next
                })
            }
        }
    }
}

/// Calls `f` on every element that becomes a token, in history order:
/// appended values, and read values of completions (reads of invocations
/// are discarded).
fn for_each_element(events: &[Event], mut f: impl FnMut(u64, &Atom)) {
    for ev in events {
        for m in &ev.mops {
            match m {
                EMop::Append { key, val } => f(*key, val),
                EMop::Read {
                    key,
                    vals: Some(vals),
                } if ev.kind != OpType::Invoke => {
                    for v in vals {
                        f(*key, v);
                    }
                }
                EMop::Read { .. } => {}
            }
        }
    }
}

/// The header of every imported history.
pub(crate) fn elle_header() -> Header {
    Header {
        v: HISTORY_VERSION,
        workload: Family::D,
        tables: vec!["elle".into()],
        indexed: Vec::new(),
        target: "elle".into(),
        seed: 0,
        profile: None,
    }
}

/// Builds the history. Op indices are positions, sessions are processes.
pub(crate) fn build(events: Vec<Event>) -> History {
    let mut tokens = Tokens::choose(&events);
    let ops = events
        .into_iter()
        .enumerate()
        .map(|(i, ev)| {
            let txn = ev
                .mops
                .iter()
                .map(|m| convert(m, ev.kind, &mut tokens))
                .collect();
            Op {
                index: i as u64,
                process: ev.process,
                session: ev.process,
                kind: ev.kind,
                time: ev.time,
                txn,
                endpoint: None,
                error: ev.error,
            }
        })
        .collect();
    History {
        header: elle_header(),
        ops,
    }
}

fn convert(m: &EMop, kind: OpType, tokens: &mut Tokens) -> Mop {
    match m {
        EMop::Append { key, val } => Mop::Ap {
            tbl: 0,
            id: *key,
            tok: tokens.token(*key, val),
        },
        EMop::Read { key, vals } => {
            let out = match (kind, vals) {
                (OpType::Invoke, _) => None,
                (OpType::Ok, None) => Some(Vec::new()),
                (_, None) => None,
                (_, Some(vs)) => Some(vs.iter().map(|v| tokens.token(*key, v)).collect()),
            };
            Mop::R {
                tbl: 0,
                id: *key,
                lock: false,
                out,
            }
        }
    }
}
