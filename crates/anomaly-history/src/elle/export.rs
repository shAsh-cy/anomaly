//! History to Elle EDN.

use super::ElleError;
use super::lex::quote;
use crate::io::History;
use crate::op::{Mop, Op, OpType, Trace};
use std::fmt::Write as _;

/// Writes one EDN operation map per line.
///
/// Only `r`, `ap`, `ins` and `ups` are allowed, all on a single table.
/// `ap` and `ins` become `[:append id tok]`; `ups` becomes
/// `[:append id tok]` followed by `[:r id trace]` when its result is known
/// (an upsert returns the trace after its own write); `r` becomes
/// `[:r id trace]` or `[:r id nil]`. Sessions and endpoints are not
/// exported; `:error` is written as a string.
pub fn export_edn(h: &History) -> Result<String, ElleError> {
    let mut table = None;
    let mut out = String::new();
    for op in &h.ops {
        for m in &op.txn {
            let tbl = m.tbl();
            match table {
                None => table = Some(tbl),
                Some(t) if t != tbl => {
                    return Err(ElleError::Export {
                        index: op.index,
                        msg: format!("uses table {tbl} after table {t}; Elle has one key space"),
                    });
                }
                Some(_) => {}
            }
        }
        write_op(op, &mut out)?;
    }
    Ok(out)
}

fn kind(k: OpType) -> &'static str {
    match k {
        OpType::Invoke => "invoke",
        OpType::Ok => "ok",
        OpType::Fail => "fail",
        OpType::Info => "info",
    }
}

fn write_op(op: &Op, out: &mut String) -> Result<(), ElleError> {
    // Writing to a String cannot fail.
    let _ = write!(
        out,
        "{{:index {}, :type :{}, :f :txn, :process {}, :time {}, :value [",
        op.index,
        kind(op.kind),
        op.process,
        op.time
    );
    let mut first = true;
    let mut sep = |out: &mut String| {
        if !first {
            out.push(' ');
        }
        first = false;
    };
    for m in &op.txn {
        match m {
            Mop::Ap { id, tok, .. } | Mop::Ins { id, tok, .. } => {
                sep(out);
                let _ = write!(out, "[:append {id} {tok}]");
            }
            Mop::Ups {
                id, tok, out: res, ..
            } => {
                sep(out);
                let _ = write!(out, "[:append {id} {tok}]");
                if let Some(t) = res {
                    sep(out);
                    write_read(*id, Some(t), out);
                }
            }
            Mop::R { id, out: res, .. } => {
                sep(out);
                write_read(*id, res.as_ref(), out);
            }
            Mop::Mv { .. } | Mop::Del { .. } | Mop::Pr { .. } | Mop::Agg { .. } => {
                return Err(ElleError::Export {
                    index: op.index,
                    msg: "only r, ap, ins and ups micro-operations can be exported".into(),
                });
            }
        }
    }
    out.push(']');
    if let Some(e) = &op.error {
        out.push_str(", :error ");
        quote(e, out);
    }
    out.push_str("}\n");
    Ok(())
}

fn write_read(id: u64, trace: Option<&Trace>, out: &mut String) {
    let _ = write!(out, "[:r {id} ");
    match trace {
        None => out.push_str("nil"),
        Some(t) => {
            out.push('[');
            for (i, tok) in t.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                let _ = write!(out, "{tok}");
            }
            out.push(']');
        }
    }
    out.push(']');
}
