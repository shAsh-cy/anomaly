//! elle-cli JSON input: JSON values to EDN values.

use super::ElleError;
use super::edn::{Bounds, Edn};
use serde_json::Value;

/// Parses a JSON array of operations or a stream of JSON values (JSONL).
/// Top-level arrays are flattened into the operation sequence.
pub(crate) fn parse_all(src: &str, b: Bounds) -> Result<Vec<Edn>, ElleError> {
    if crate::io::depth_exceeds(src.as_bytes(), b.depth) {
        return Err(ElleError::Limit {
            what: "nesting depth",
        });
    }
    let mut out = Vec::new();
    for value in serde_json::Deserializer::from_str(src).into_iter::<Value>() {
        let value = value.map_err(|e| ElleError::Syntax {
            line: e.line() as u64,
            msg: e.to_string(),
        })?;
        match value {
            Value::Array(items) => {
                for item in items {
                    push_top(&mut out, convert(item, 1, b)?, b)?;
                }
            }
            v => push_top(&mut out, convert(v, 0, b)?, b)?,
        }
    }
    Ok(out)
}

fn push_top(out: &mut Vec<Edn>, v: Edn, b: Bounds) -> Result<(), ElleError> {
    if out.len() >= b.top {
        return Err(ElleError::Limit {
            what: "list length",
        });
    }
    out.push(v);
    Ok(())
}

/// Converts one value. `depth` is the nesting of `v`; the pre-scan in
/// [`parse_all`] already bounds it, and the check here keeps the
/// recursion bounded on its own.
fn convert(v: Value, depth: usize, b: Bounds) -> Result<Edn, ElleError> {
    let child = depth.saturating_add(1);
    if child > b.depth.saturating_add(1) {
        return Err(ElleError::Limit {
            what: "nesting depth",
        });
    }
    Ok(match v {
        Value::Null => Edn::Nil,
        Value::Bool(x) => Edn::Bool(x),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => Edn::Int(i128::from(i)),
            (None, Some(u)) => Edn::Int(i128::from(u)),
            _ => Edn::Num(n.to_string()),
        },
        Value::String(s) => Edn::Str(s),
        Value::Array(items) => {
            check_len(items.len(), b)?;
            Edn::Vec(
                items
                    .into_iter()
                    .map(|x| convert(x, child, b))
                    .collect::<Result<_, _>>()?,
            )
        }
        Value::Object(map) => {
            check_len(map.len(), b)?;
            let mut pairs = Vec::with_capacity(map.len());
            for (k, x) in map {
                pairs.push((Edn::Str(k), convert(x, child, b)?));
            }
            Edn::Map(pairs)
        }
    })
}

fn check_len(len: usize, b: Bounds) -> Result<(), ElleError> {
    if len > b.list {
        return Err(ElleError::Limit {
            what: "list length",
        });
    }
    Ok(())
}
