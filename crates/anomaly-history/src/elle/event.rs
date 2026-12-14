//! Elle operation maps to typed events.

use super::ElleError;
use super::edn::{self, Edn};
use crate::io::Limits;
use crate::op::OpType;

/// An appended or read list element. Elle values are usually integers but
/// any atom is accepted and interned.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Atom {
    Int(i128),
    Str(String),
    Kw(String),
}

/// One Elle micro-operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EMop {
    Append { key: u64, val: Atom },
    Read { key: u64, vals: Option<Vec<Atom>> },
}

/// One `:f :txn` operation of an integer process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Event {
    pub(crate) kind: OpType,
    pub(crate) process: u32,
    pub(crate) time: u64,
    pub(crate) mops: Vec<EMop>,
    pub(crate) error: Option<String>,
}

/// Depth to which a non-string `:error` value is printed.
const ERROR_PRINT_DEPTH: usize = 8;

/// Converts top-level forms to events. A single top-level vector or list
/// is unwrapped. Operations of non-integer processes and with `:f` other
/// than `:txn` are skipped.
pub(crate) fn events(forms: &[Edn], limits: &Limits) -> Result<Vec<Event>, ElleError> {
    let forms = match forms {
        [one] => one.seq().unwrap_or(forms),
        _ => forms,
    };
    let mut out = Vec::new();
    for (pos, form) in forms.iter().enumerate() {
        let pos = pos as u64;
        if let Some(ev) = event(form, limits).map_err(|msg| shape(pos, form, msg))? {
            if out.len() as u64 >= limits.max_ops {
                return Err(ElleError::Limit {
                    what: "operation count",
                });
            }
            out.push(ev);
        }
    }
    Ok(out)
}

fn shape(pos: u64, form: &Edn, msg: String) -> ElleError {
    let msg = match form.get("index") {
        Some(Edn::Int(i)) => format!("(:index {i}) {msg}"),
        _ => msg,
    };
    ElleError::Shape { pos, msg }
}

fn event(form: &Edn, limits: &Limits) -> Result<Option<Event>, String> {
    if !matches!(form, Edn::Map(_)) {
        return Err("expected a map".into());
    }
    let process = match form.get("process") {
        Some(Edn::Int(p)) => u32::try_from(*p).map_err(|_| format!("process {p} out of range"))?,
        _ => return Ok(None),
    };
    if form.get("f").and_then(Edn::name) != Some("txn") {
        return Ok(None);
    }
    let kind = match form.get("type").and_then(Edn::name) {
        Some("invoke") => OpType::Invoke,
        Some("ok") => OpType::Ok,
        Some("fail") => OpType::Fail,
        Some("info") => OpType::Info,
        _ => return Err("missing or unknown :type".into()),
    };
    let time = match form.get("time") {
        None | Some(Edn::Nil) => 0,
        Some(Edn::Int(t)) => u64::try_from(*t).map_err(|_| format!("time {t} out of range"))?,
        Some(_) => return Err(":time is not an integer".into()),
    };
    let mops = match form.get("value") {
        None | Some(Edn::Nil) => Vec::new(),
        Some(v) => {
            let items = v.seq().ok_or(":value is not a vector")?;
            if items.len() > limits.max_mops {
                return Err(format!(
                    "transaction has {} micro-operations, limit {}",
                    items.len(),
                    limits.max_mops
                ));
            }
            items.iter().map(mop).collect::<Result<_, _>>()?
        }
    };
    let error = match form.get("error") {
        None | Some(Edn::Nil) => None,
        Some(Edn::Str(s)) => Some(s.clone()),
        Some(v) => {
            let mut s = String::new();
            edn::print(v, ERROR_PRINT_DEPTH, &mut s);
            Some(s)
        }
    };
    Ok(Some(Event {
        kind,
        process,
        time,
        mops,
        error,
    }))
}

fn mop(m: &Edn) -> Result<EMop, String> {
    let Some([f, key, val]) = m.seq() else {
        return Err("micro-operation is not a 3-element vector".into());
    };
    let key = match key {
        Edn::Int(k) => u64::try_from(*k).ok(),
        _ => None,
    }
    .ok_or("key must be a non-negative integer")?;
    match f.name() {
        Some("append") => Ok(EMop::Append {
            key,
            val: atom(val)?,
        }),
        Some("r") => {
            let vals = match val {
                Edn::Nil => None,
                v => {
                    let xs = v.seq().ok_or("read result is not a vector or nil")?;
                    Some(xs.iter().map(atom).collect::<Result<_, _>>()?)
                }
            };
            Ok(EMop::Read { key, vals })
        }
        _ => Err("micro-operation function must be :append or :r".into()),
    }
}

fn atom(v: &Edn) -> Result<Atom, String> {
    match v {
        Edn::Int(i) => Ok(Atom::Int(*i)),
        Edn::Str(s) => Ok(Atom::Str(s.clone())),
        Edn::Kw(s) => Ok(Atom::Kw(s.clone())),
        _ => Err("list elements must be integers, strings or keywords".into()),
    }
}
