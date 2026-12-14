//! Predicates over the `attr` column (SPEC section 3.2).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `lo <= attr <= hi`, either bound optional, optionally `AND grp = g`.
///
/// `attr >= a` is `{lo: a}`, `attr <= b` is `{hi: b}`, `BETWEEN a AND b` is both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
pub struct Pred {
    /// Inclusive lower bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub lo: Option<i64>,
    /// Inclusive upper bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub hi: Option<i64>,
    /// Optional partition label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grp: Option<i16>,
}

impl Pred {
    /// Whether a live row with this `attr` and `grp` satisfies the predicate.
    pub fn sat(&self, attr: i64, grp: i16) -> bool {
        self.lo.is_none_or(|lo| attr >= lo)
            && self.hi.is_none_or(|hi| attr <= hi)
            && self.grp.is_none_or(|g| g == grp)
    }
}

#[cfg(test)]
mod tests {
    use super::Pred;

    #[test]
    fn sat_bounds() {
        let p = Pred {
            lo: Some(1),
            hi: Some(2),
            grp: None,
        };
        assert!(!p.sat(0, 0));
        assert!(p.sat(1, 0));
        assert!(p.sat(2, 5));
        assert!(!p.sat(3, 0));
        let g = Pred {
            lo: None,
            hi: None,
            grp: Some(1),
        };
        assert!(g.sat(-9, 1));
        assert!(!g.sat(-9, 0));
    }
}
