//! Plain-text rendering helpers shared by findings and narration.

use anomaly_history::Pred;

/// `attr >= 3`, `attr <= 5`, `attr between 1 and 4`, with `and grp = g`.
pub(crate) fn pred_text(p: &Pred) -> String {
    let mut s = match (p.lo, p.hi) {
        (Some(lo), Some(hi)) => format!("attr between {lo} and {hi}"),
        (Some(lo), None) => format!("attr >= {lo}"),
        (None, Some(hi)) => format!("attr <= {hi}"),
        (None, None) => String::from("any attr"),
    };
    if let Some(g) = p.grp {
        s.push_str(" and grp = ");
        s.push_str(&g.to_string());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders() {
        let p = |lo, hi, grp| Pred { lo, hi, grp };
        assert_eq!(
            pred_text(&p(Some(1), Some(4), None)),
            "attr between 1 and 4"
        );
        assert_eq!(
            pred_text(&p(Some(3), None, Some(2))),
            "attr >= 3 and grp = 2"
        );
        assert_eq!(pred_text(&p(None, Some(5), None)), "attr <= 5");
        assert_eq!(pred_text(&p(None, None, None)), "any attr");
    }
}
