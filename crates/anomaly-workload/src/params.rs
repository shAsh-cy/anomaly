//! Generator parameters and the plan type handed to a runner.

use anomaly_history::{Family, Mop};

/// Endpoint label for the primary.
pub const PRIMARY: &str = "primary";
/// Endpoint label for the connection pooler (routes to the primary).
pub const POOLER: &str = "pooler";
/// Prefix of replica endpoint labels: `replica-0`, `replica-1`, ...
pub const REPLICA_PREFIX: &str = "replica-";

/// Most micro-operations a generated transaction may hold.
pub const MAX_MOPS: u8 = 6;
/// Most micro-operations in the family B setup transaction (the history
/// reader's default `max_mops` limit).
pub const MAX_SETUP_MOPS: u32 = 64;

/// Tunable shape of a workload. Values out of range are clamped by
/// [`GenParams::clamped`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenParams {
    /// Number of table pairs; each pair is one plain and one indexed table.
    /// Family D always uses a single plain table.
    pub table_pairs: u16,
    /// Size of the hot key set per table.
    pub hot_keys: u32,
    /// Writes after which a hot key is retired and replaced (Elle-style
    /// rotation).
    pub writes_per_key: u32,
    /// Upper bound on micro-operations per transaction, 1 to 6.
    pub max_mops: u8,
    /// Upper bound used to draw `attr` values and predicate bounds.
    pub attr_max: i64,
    /// Number of `grp` partitions; 0 or 1 disables `grp` predicates.
    pub groups: i16,
    /// Family B: rows pre-inserted per table by the setup transaction.
    pub b_rows: u32,
    /// Family E: number of replica endpoints.
    pub replicas: u8,
    /// Family E: underlying family, A or D.
    pub e_base: Family,
}

impl Default for GenParams {
    fn default() -> Self {
        GenParams {
            table_pairs: 1,
            hot_keys: 4,
            writes_per_key: 12,
            max_mops: MAX_MOPS,
            attr_max: 4,
            groups: 0,
            b_rows: 24,
            replicas: 2,
            e_base: Family::A,
        }
    }
}

impl GenParams {
    /// Copy with every field forced into its valid range.
    #[must_use]
    pub fn clamped(self, family: Family) -> GenParams {
        let mut p = self;
        p.table_pairs = p.table_pairs.clamp(1, 16);
        p.hot_keys = p.hot_keys.max(1);
        p.writes_per_key = p.writes_per_key.max(1);
        p.max_mops = p.max_mops.clamp(1, MAX_MOPS);
        p.attr_max = p.attr_max.clamp(1, 1 << 20);
        p.groups = p.groups.max(0);
        if !matches!(p.e_base, Family::A | Family::D) {
            p.e_base = Family::A;
        }
        let tables = u32::from(Self::tables_for(family, &p));
        p.b_rows = p.b_rows.clamp(1, (MAX_SETUP_MOPS / tables.max(1)).max(1));
        p
    }

    /// Number of tables a family uses with these parameters.
    pub(crate) fn tables_for(family: Family, p: &GenParams) -> u16 {
        match Self::shape(family, p) {
            Family::D => 1,
            _ => p.table_pairs.saturating_mul(2),
        }
    }

    /// The family whose micro-operation mix is used (E delegates to its base).
    pub(crate) fn shape(family: Family, p: &GenParams) -> Family {
        if family == Family::E {
            p.e_base
        } else {
            family
        }
    }
}

/// One generated transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxnPlan {
    /// Micro-operations, every `out` set to `None`.
    pub txn: Vec<Mop>,
    /// Session the transaction should run in, if the generator cares.
    /// The generators in this crate leave it `None`: a runner uses one
    /// session per client.
    pub session_hint: Option<u32>,
    /// Endpoint label (family E only): `primary`, `pooler` or `replica-N`.
    pub endpoint: Option<String>,
}
