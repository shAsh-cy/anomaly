//! Multi-version row storage.

use anomaly_history::Token;
use std::collections::BTreeMap;

/// Engine-internal transaction number; also the index of the transaction
/// in [`crate::GroundTruth::txns`].
pub type TxnId = u32;

/// A physical row. `dup` is 0 except for a second live row with the same
/// id (created only by P5) or a row re-inserted after a delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowKey {
    /// Table index.
    pub tbl: u16,
    /// Primary key.
    pub id: u64,
    /// Physical row number among rows with this id.
    pub dup: u32,
}

/// One version of a physical row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    /// The token that created this version.
    pub tok: Token,
    /// Full trace, including `tok`. A tombstone's trace ends in the delete
    /// token; reads of a tombstone return `[]`.
    pub trace: Vec<Token>,
    pub attr: i64,
    pub wbit: u32,
    pub grp: i16,
    /// Tombstone.
    pub dead: bool,
    pub writer: TxnId,
    /// Clock at which the version was written.
    pub created: u64,
    /// `attr` the secondary index lists this version under until
    /// `index_fix_at` (equal to `attr` unless the write moved the row).
    pub index_attr: i64,
    /// Clock from which the version is visible to snapshots taken later;
    /// `None` while its writer is active (or after it aborted).
    pub visible_from: Option<u64>,
}

/// A physical row: versions in installation order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Row {
    pub versions: Vec<Version>,
}

impl Row {
    /// Index of the last version satisfying `sees`.
    pub fn last_where(&self, sees: impl Fn(&Version) -> bool) -> Option<usize> {
        self.versions.iter().rposition(sees)
    }

    /// Index of the latest committed version or own version of `me`.
    pub fn latest_committed(&self, me: TxnId) -> Option<usize> {
        self.last_where(|v| v.writer == me || v.visible_from.is_some())
    }

    pub fn get(&self, i: Option<usize>) -> Option<&Version> {
        i.and_then(|i| self.versions.get(i))
    }
}

/// All tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Store {
    tables: Vec<BTreeMap<(u64, u32), Row>>,
}

impl Store {
    pub fn new(tables: usize) -> Self {
        Store {
            tables: vec![BTreeMap::new(); tables],
        }
    }

    /// Physical rows with this id, in `dup` order.
    pub fn rows_of(&self, tbl: u16, id: u64) -> impl Iterator<Item = (RowKey, &Row)> {
        self.tables
            .get(usize::from(tbl))
            .into_iter()
            .flat_map(move |t| t.range((id, 0)..=(id, u32::MAX)))
            .map(move |(&(id, dup), r)| (RowKey { tbl, id, dup }, r))
    }

    /// Every physical row of a table, in key order.
    pub fn table(&self, tbl: u16) -> impl Iterator<Item = (RowKey, &Row)> {
        self.tables
            .get(usize::from(tbl))
            .into_iter()
            .flat_map(|t| t.iter())
            .map(move |(&(id, dup), r)| (RowKey { tbl, id, dup }, r))
    }

    /// Every physical row.
    pub fn all(&self) -> impl Iterator<Item = (RowKey, &Row)> {
        (0..self.tables.len()).flat_map(|t| self.table(u16::try_from(t).unwrap_or(u16::MAX)))
    }

    pub fn row(&self, k: RowKey) -> Option<&Row> {
        self.tables.get(usize::from(k.tbl))?.get(&(k.id, k.dup))
    }

    pub fn row_mut(&mut self, k: RowKey) -> Option<&mut Row> {
        self.tables
            .get_mut(usize::from(k.tbl))?
            .get_mut(&(k.id, k.dup))
    }

    /// Create a new physical row for `id` holding one version.
    pub fn insert_row(&mut self, tbl: u16, id: u64, v: Version) -> RowKey {
        let dup = self
            .rows_of(tbl, id)
            .last()
            .map_or(0, |(k, _)| k.dup.saturating_add(1));
        if let Some(t) = self.tables.get_mut(usize::from(tbl)) {
            t.insert((id, dup), Row { versions: vec![v] });
        }
        RowKey { tbl, id, dup }
    }

    /// Drop every version written by `t` that never became visible, and
    /// rows left empty.
    pub fn discard(&mut self, keys: &[RowKey], t: TxnId) {
        for k in keys {
            let Some(tab) = self.tables.get_mut(usize::from(k.tbl)) else {
                continue;
            };
            if let Some(row) = tab.get_mut(&(k.id, k.dup)) {
                row.versions
                    .retain(|v| v.writer != t || v.visible_from.is_some());
                if row.versions.is_empty() {
                    tab.remove(&(k.id, k.dup));
                }
            }
        }
    }
}
