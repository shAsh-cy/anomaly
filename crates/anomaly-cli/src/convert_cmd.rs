//! `anomaly convert`: a history to the input of an external checker.

use crate::check_cmd::read_capped;
use anomaly_history::Mop;
use anomaly_history::elle::export_edn;
use anomaly_history::io::{History, Limits, read_history};
use anomaly_history::project::{item_projection, register_projection, write_register_text};
use anyhow::{Context, Result, bail};
use std::path::Path;

/// Output formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Elle (and adya) list-append EDN of the item projection.
    Elle,
    /// Plain register text of the register projection.
    Register,
}

impl Format {
    /// Parse `--to`.
    pub fn parse(s: &str) -> Result<Format> {
        match s {
            "elle" | "edn" => Ok(Format::Elle),
            "register" => Ok(Format::Register),
            other => bail!("unknown format {other:?}; expected elle or register"),
        }
    }
}

/// Elle EDN of the item projection of `h`, without unobserved appends.
///
/// An update that finds no row changes nothing (SPEC section 3, ADR
/// 0010), but Elle and adya read every committed append as applied: an
/// append that no read shows is placed after every observed element, which
/// turns a no-op update into an invented `ww` or `rw` dependency (false
/// G0, G1c, G-single and internal reports on correct histories). Dropping
/// the appends whose token no read observed removes only constraints, so
/// it can hide anomalies from the external checker but never create one.
/// Inserts are kept: a committed insert always created its row.
pub fn item_edn(h: &History) -> Result<String> {
    let inserts: std::collections::BTreeSet<u64> = h
        .ops
        .iter()
        .flat_map(|o| &o.txn)
        .filter_map(|m| match m {
            Mop::Ins { tok, .. } => Some(*tok),
            _ => None,
        })
        .collect();
    let p = drop_unobserved(item_projection(h).context("item projection")?, &inserts);
    export_edn(&p).context("EDN export")
}

/// Remove `ap` micro-operations whose token appears in no read result,
/// except tokens in `keep` (inserts, which never change nothing: a
/// duplicate insert fails its transaction).
pub fn drop_unobserved(mut h: History, keep: &std::collections::BTreeSet<u64>) -> History {
    let seen: std::collections::BTreeSet<u64> = h
        .ops
        .iter()
        .flat_map(|o| &o.txn)
        .filter_map(|m| match m {
            Mop::R { out: Some(t), .. } => Some(t.iter().copied()),
            _ => None,
        })
        .flatten()
        .collect();
    for op in &mut h.ops {
        op.txn.retain(
            |m| !matches!(m, Mop::Ap { tok, .. } if !seen.contains(tok) && !keep.contains(tok)),
        );
    }
    h
}

/// Convert `h` to `format`.
pub fn convert(h: &History, format: Format) -> Result<String> {
    match format {
        Format::Elle => item_edn(h),
        Format::Register => {
            let r = register_projection(h).context("register projection")?;
            Ok(write_register_text(&r))
        }
    }
}

/// Read a history file.
pub fn load(path: &Path) -> Result<History> {
    let text = read_capped(path)?;
    read_history(&text, &Limits::default()).with_context(|| format!("parsing {}", path.display()))
}

/// Read a trusted, locally generated history file of any size.
pub fn load_unbounded(path: &Path) -> Result<History> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let limits = Limits {
        max_bytes: u64::MAX,
        max_ops: u64::MAX,
        ..Limits::default()
    };
    read_history(&text, &limits).with_context(|| format!("parsing {}", path.display()))
}

/// `anomaly convert FILE --to F [-o OUT]`.
pub fn run(file: &Path, to: &str, out: Option<&Path>) -> Result<i32> {
    let text = convert(&load(file)?, Format::parse(to)?)?;
    match out {
        Some(p) => std::fs::write(p, text).with_context(|| format!("writing {}", p.display()))?,
        None => print!("{text}"),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anomaly_workload::{GenParams, Generator};

    #[test]
    fn converts_both_formats() {
        assert!(Format::parse("x").is_err());
        let g = Generator::new(anomaly_history::Family::A, 1, GenParams::default());
        let h = History {
            header: g.header(),
            ops: Vec::new(),
        };
        assert_eq!(convert(&h, Format::Elle).unwrap(), "");
        assert!(convert(&h, Format::Register).is_ok());
        assert_eq!(Format::parse("edn").unwrap(), Format::Elle);
        let op = |kind, txn| anomaly_history::Op {
            index: 0,
            process: 0,
            session: 0,
            kind,
            time: 0,
            txn,
            endpoint: None,
            error: None,
        };
        let ap = |tok| Mop::Ap { tbl: 0, id: 1, tok };
        let r = Mop::R {
            tbl: 0,
            id: 1,
            lock: false,
            out: Some(vec![2]),
        };
        let h = History {
            header: h.header,
            ops: vec![op(anomaly_history::OpType::Ok, vec![ap(1), ap(2), r])],
        };
        let d = drop_unobserved(h.clone(), &std::collections::BTreeSet::new());
        assert_eq!(d.ops[0].txn.len(), 2);
        let d = drop_unobserved(h, &[1].into_iter().collect());
        assert_eq!(d.ops[0].txn.len(), 3);
    }
}
