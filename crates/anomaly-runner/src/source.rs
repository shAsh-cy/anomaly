//! Where transactions come from. The runner does not depend on the
//! workload generators; the CLI hands it a [`TxnSource`].

use anomaly_history::rng::SplitMix64;
use anomaly_history::{Mop, Token};
use anomaly_target::EndpointKind;

/// One planned transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// Micro-operations with `out` unset.
    pub txn: Vec<Mop>,
    /// Endpoint to run on; `None` keeps the session's current endpoint.
    pub endpoint: Option<EndpointKind>,
}

/// A source of transactions shared by all client processes.
pub trait TxnSource: Send {
    /// The next transaction for `process`, or `None` when the workload is
    /// finished.
    fn next(&mut self, process: u32) -> Option<Planned>;

    /// The same transaction with fresh write tokens, for a retry under a
    /// new transaction. Tokens must stay globally unique.
    fn retoken(&mut self, txn: &[Mop]) -> Vec<Mop>;
}

/// Replace every write token in `txn` using `fresh`.
pub fn retoken_with(txn: &[Mop], mut fresh: impl FnMut() -> Token) -> Vec<Mop> {
    txn.iter()
        .cloned()
        .map(|mut m| {
            match &mut m {
                Mop::Ap { tok, .. }
                | Mop::Mv { tok, .. }
                | Mop::Ins { tok, .. }
                | Mop::Del { tok, .. }
                | Mop::Ups { tok, .. } => *tok = fresh(),
                Mop::R { .. } | Mop::Pr { .. } | Mop::Agg { .. } => {}
            }
            m
        })
        .collect()
}

/// A small built-in list-append source (family D shape): rows are
/// inserted first, then transactions of 1 to 4 appends and item reads
/// over a hot key space. Used by the smoke test and by the CLI until the
/// workload generators are wired in.
#[derive(Debug, Clone)]
pub struct ListAppendSource {
    rng: SplitMix64,
    tables: u16,
    keys: u64,
    next_tok: Token,
    inserted: u64,
    remaining: Option<u64>,
}

impl ListAppendSource {
    /// A source over `tables` tables with `keys` rows each, stopping after
    /// `limit` transactions if given.
    pub fn new(seed: u64, tables: u16, keys: u64, limit: Option<u64>) -> Self {
        ListAppendSource {
            rng: SplitMix64::new(seed),
            tables: tables.max(1),
            keys: keys.max(1),
            next_tok: 1,
            inserted: 0,
            remaining: limit,
        }
    }

    fn tok(&mut self) -> Token {
        let t = self.next_tok;
        self.next_tok += 1;
        t
    }

    fn row(&mut self) -> (u16, u64) {
        let tbl = u16::try_from(self.rng.below(u64::from(self.tables))).unwrap_or(0);
        (tbl, self.rng.below(self.keys))
    }
}

impl TxnSource for ListAppendSource {
    fn next(&mut self, _process: u32) -> Option<Planned> {
        if let Some(r) = self.remaining.as_mut() {
            *r = r.checked_sub(1)?;
        }
        let total = u64::from(self.tables) * self.keys;
        if self.inserted < total {
            let i = self.inserted;
            self.inserted += 1;
            let tbl = u16::try_from(i / self.keys).unwrap_or(0);
            let id = i % self.keys;
            let tok = self.tok();
            // One distinct weight per row within a group of at most 63 rows
            // (ADR 0013).
            let per = u64::from(anomaly_history::MAX_WBIT) + 1;
            let wbit = u32::try_from(id % per).unwrap_or(0);
            let grp = i16::try_from(id / per).unwrap_or(i16::MAX);
            return Some(Planned {
                txn: vec![Mop::Ins {
                    tbl,
                    id,
                    tok,
                    attr: 0,
                    wbit,
                    grp,
                }],
                endpoint: None,
            });
        }
        let n = 1 + self.rng.below(4);
        let mut txn = Vec::new();
        for _ in 0..n {
            let (tbl, id) = self.row();
            if self.rng.chance(1, 2) {
                let tok = self.tok();
                txn.push(Mop::Ap { tbl, id, tok });
            } else {
                txn.push(Mop::R {
                    tbl,
                    id,
                    lock: false,
                    out: None,
                });
            }
        }
        Some(Planned {
            txn,
            endpoint: None,
        })
    }

    fn retoken(&mut self, txn: &[Mop]) -> Vec<Mop> {
        retoken_with(txn, || self.tok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_then_mixes_and_retokens() {
        let mut s = ListAppendSource::new(1, 2, 2, Some(20));
        let mut toks = std::collections::HashSet::new();
        let mut n = 0;
        while let Some(p) = s.next(0) {
            if n < 4 {
                assert!(matches!(p.txn[0], Mop::Ins { .. }));
            }
            for m in &p.txn {
                if let Some(t) = m.written_token() {
                    assert!(toks.insert(t));
                }
            }
            let again = s.retoken(&p.txn);
            for (a, b) in p.txn.iter().zip(&again) {
                if let (Some(x), Some(y)) = (a.written_token(), b.written_token()) {
                    assert_ne!(x, y);
                    assert!(toks.insert(y));
                }
            }
            n += 1;
        }
        assert_eq!(n, 20);
        let a: Vec<_> = (0..10)
            .filter_map(|_| ListAppendSource::new(5, 1, 3, None).next(0))
            .collect();
        let b: Vec<_> = (0..10)
            .filter_map(|_| ListAppendSource::new(5, 1, 3, None).next(0))
            .collect();
        assert_eq!(a, b);
    }
}
