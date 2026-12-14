//! Plain-text narration of an anomaly, generated only from the structured
//! proof in the report: one sentence per witness edge.

use crate::text::pred_text;
use anomaly_history::{EdgeKind, Justification, Report, RuleId, VersionInfo, WitnessEdge};

/// Narrate anomaly `anomaly_id` of `report`; `None` if there is no such id.
pub fn narrate(report: &Report, anomaly_id: u32) -> Option<String> {
    let a = report.anomalies.iter().find(|a| a.id == anomaly_id)?;
    if a.edges.is_empty() {
        return Some(format!("{}: {}", a.name, a.detail));
    }
    let mut out = format!("{} cycle over {} transactions.", a.name, a.edges.len());
    for e in &a.edges {
        out.push(' ');
        out.push_str(&sentence(e));
    }
    Some(out)
}

fn ver(v: Option<&VersionInfo>) -> String {
    match v {
        None => "an unknown version".to_string(),
        Some(v) => match (v.token, v.tombstone) {
            (None, _) => "absent".to_string(),
            (Some(t), true) => format!("tombstone {t}"),
            (Some(t), false) => t.to_string(),
        },
    }
}

fn row(j: &Justification) -> String {
    match (j.row, j.tbl) {
        (Some(r), Some(0) | None) => format!("row {r}"),
        (Some(r), Some(t)) => format!("row {r} of table {t}"),
        (None, _) => "a row".to_string(),
    }
}

fn at(j: &Justification, i: Option<u32>) -> Option<&VersionInfo> {
    j.versions.get(i? as usize)
}

/// The first version after index `i` written by transaction `t`: the
/// next installed version, skipping intermediate writes of others.
fn later_by(j: &Justification, i: Option<u32>, t: u32) -> Option<&VersionInfo> {
    let i = i? as usize;
    j.versions.iter().skip(i + 1).find(|v| v.writer == Some(t))
}

fn list(j: &Justification, lo: u32, hi: u32) -> String {
    let names: Vec<String> = (lo..=hi).map(|i| ver(at(j, Some(i)))).collect();
    format!("[{}]", names.join(", "))
}

fn or_list(j: &Justification, lo: u32, hi: u32) -> String {
    let names: Vec<String> = (lo..=hi).map(|i| ver(at(j, Some(i)))).collect();
    names.join(" or ")
}

fn sentence(e: &WitnessEdge) -> String {
    let (src, dst, j) = (e.from, e.to, &e.proof);
    let rown = row(j);
    let obs = ver(at(j, j.observed));
    let next = ver(later_by(j, j.observed, dst));
    let pred = j.pred.as_ref().map_or_else(String::new, pred_text);
    match (j.rule, e.kind) {
        (RuleId::Process, _) => {
            format!("T{src} completed before T{dst} started in the same process.")
        }
        (RuleId::Session, _) => {
            format!("T{src} completed before T{dst} started in the same session.")
        }
        (RuleId::Realtime, _) => format!("T{src} completed before T{dst} started in real time."),
        (RuleId::ItemWw, _) => format!(
            "T{src} wrote version {obs} of {rown} and T{dst} wrote the later version {next}, so T{src} precedes T{dst}."
        ),
        (RuleId::ItemWr, _) => format!("T{dst} read version {obs} of {rown}, written by T{src}."),
        (RuleId::ItemRw, _) => format!(
            "T{src} read version {obs} of {rown} and T{dst} wrote the later version {next}, so T{src} precedes T{dst}."
        ),
        (RuleId::H1, EdgeKind::Wr) => format!(
            "T{dst} read rows with {pred} and returned {rown} at version {obs}, written by T{src}."
        ),
        (RuleId::H1, _) => format!(
            "T{src} read rows with {pred} and returned {rown} at version {obs}, and T{dst} wrote the later version {next}, so T{src} precedes T{dst}."
        ),
        (RuleId::H7, _) => {
            format!("T{dst} upserted {rown} after reading version {obs}, written by T{src}.")
        }
        (RuleId::H4Hi | RuleId::H4Lo | RuleId::H6, _) => bound(e, &rown, &pred),
    }
}

fn bound(e: &WitnessEdge, rown: &str, pred: &str) -> String {
    let (src, dst, j) = (e.from, e.to, &e.proof);
    let (lo, hi) = j.candidates.unwrap_or((0, 0));
    let succ = ver(later_by(j, Some(hi), dst));
    let matched = j.rule == RuleId::H6 && lo > 0;
    let verb = if j.rule == RuleId::H6 {
        "computed an aggregate over rows with"
    } else {
        "read rows with"
    };
    if e.kind == EdgeKind::Wr {
        let first = ver(at(j, Some(lo)));
        return format!(
            "T{dst} {verb} {pred} and counted {rown}, so it read version {first} or a later one, and T{src} wrote {first}."
        );
    }
    let unsure = (lo..=hi).any(|i| at(j, Some(i)).is_none_or(|v| v.sat.is_none()));
    let (seen, does, doesnt) = match (matched, unsure, j.rule == RuleId::H6) {
        (true, _, _) => ("counted", "can match", "does not"),
        (false, true, true) => ("did not count", "may not match", "does"),
        (false, false, true) => ("did not count", "do not match", "does"),
        (false, true, false) => ("did not return", "may not match", "does"),
        (false, false, false) => ("did not return", "do not match", "does"),
    };
    format!(
        "T{src} {verb} {pred} and {seen} {rown}. {} versions {} {does} and {succ} {doesnt}, so T{src} read {} and precedes T{dst}, which wrote {succ}.",
        capital(rown),
        list(j, lo, hi),
        or_list(j, lo, hi)
    )
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(x) => x.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_history::{
        Anomaly, AnomalyClass, CycleBase, EdgeSource, NonCycle, OrderTag, Pred, REPORT_VERSION,
        Report,
    };

    fn v(token: Option<u64>, sat: Option<bool>, writer: Option<u32>) -> VersionInfo {
        VersionInfo {
            token,
            tombstone: false,
            attr: None,
            sat,
            writer,
        }
    }

    fn edge(
        kind: EdgeKind,
        rule: RuleId,
        cand: Option<(u32, u32)>,
        obs: Option<u32>,
    ) -> WitnessEdge {
        WitnessEdge {
            from: 1,
            to: 2,
            kind,
            source: EdgeSource::Predicate,
            proof: Justification {
                rule,
                tbl: Some(1),
                row: Some(7),
                pred: Some(Pred {
                    lo: Some(3),
                    hi: None,
                    grp: None,
                }),
                versions: vec![
                    v(None, Some(false), None),
                    v(Some(10), None, Some(1)),
                    VersionInfo {
                        tombstone: true,
                        ..v(Some(11), Some(true), Some(2))
                    },
                ],
                candidates: cand,
                observed: obs,
                ops: vec![1, 2],
            },
        }
    }

    #[test]
    fn every_rule_has_a_sentence() {
        let es = [
            edge(EdgeKind::Ww, RuleId::ItemWw, None, Some(1)),
            edge(EdgeKind::Wr, RuleId::ItemWr, None, Some(1)),
            edge(EdgeKind::Rw, RuleId::ItemRw, None, Some(0)),
            edge(EdgeKind::Wr, RuleId::H1, None, Some(1)),
            edge(EdgeKind::Rw, RuleId::H1, None, Some(1)),
            edge(EdgeKind::Wr, RuleId::H7, None, Some(1)),
            edge(EdgeKind::Rw, RuleId::H4Hi, Some((0, 1)), None),
            edge(EdgeKind::Rw, RuleId::H6, Some((0, 0)), None),
            edge(EdgeKind::Rw, RuleId::H6, Some((1, 1)), None),
            edge(EdgeKind::Wr, RuleId::H6, Some((1, 2)), None),
            edge(EdgeKind::Process, RuleId::Process, None, None),
            edge(EdgeKind::Session, RuleId::Session, None, None),
            edge(EdgeKind::Realtime, RuleId::Realtime, None, None),
        ];
        let texts: Vec<String> = es.iter().map(sentence).collect();
        assert!(texts[0].contains("tombstone 11"), "{}", texts[0]);
        assert!(texts[2].contains("version absent of row 7 of table 1"));
        assert_eq!(
            texts[6],
            "T1 read rows with attr >= 3 and did not return row 7 of table 1. Row 7 of table 1 versions [absent, 10] may not match and tombstone 11 does, so T1 read absent or 10 and precedes T2, which wrote tombstone 11."
        );
        assert!(texts[7].contains("do not match"), "{}", texts[7]);
        assert!(texts[8].contains("counted row 7"), "{}", texts[8]);
        assert!(texts[9].contains("so it read version 10 or a later one"));
        assert!(texts[12].contains("real time"));
        let mut r = Report {
            v: REPORT_VERSION,
            models: vec![],
            weakest_ruled_out: None,
            anomalies: vec![Anomaly {
                id: 3,
                class: AnomalyClass::Single {
                    which: NonCycle::G1a,
                },
                name: "G1a".into(),
                txns: vec![],
                edges: vec![],
                detail: "x".into(),
            }],
            timings: vec![],
            counts: anomaly_history::Counts::default(),
            budget_exhausted: false,
        };
        assert_eq!(narrate(&r, 3).as_deref(), Some("G1a: x"));
        r.anomalies[0].edges = es[..2].to_vec();
        r.anomalies[0].class = AnomalyClass::Cycle {
            base: CycleBase::G1c,
            order: OrderTag::None,
        };
        r.anomalies[0].name = "G1c".into();
        assert!(narrate(&r, 3).unwrap().starts_with("G1c cycle over 2"));
        assert_eq!(ver(None), "an unknown version");
        assert_eq!(capital(""), "");
        let mut j = es[0].proof.clone();
        j.row = None;
        assert_eq!(row(&j), "a row");
        j.row = Some(1);
        j.tbl = Some(0);
        assert_eq!(row(&j), "row 1");
    }
}
