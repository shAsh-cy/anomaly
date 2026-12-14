//! Options passed from the worker as JSON.

use anomaly_core::check::CheckOptions;
use anomaly_history::io::Limits;
use serde_json::Value;

/// Parsed options: checker options plus input limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmOptions {
    /// Options for `anomaly_core::check`. `budget_ms` is always `None`.
    pub check: CheckOptions,
    /// Input limits; only `max_bytes` is configurable.
    pub limits: Limits,
}

impl WasmOptions {
    /// Parse `{"models":[..],"step_budget":N,"max_bytes":N}`; every field is
    /// optional and an empty string means defaults.
    pub fn parse(json: &str) -> Result<Self, String> {
        let mut out = WasmOptions {
            check: CheckOptions::default(),
            limits: Limits::default(),
        };
        if json.trim().is_empty() {
            return Ok(out);
        }
        let value: Value =
            serde_json::from_str(json).map_err(|e| format!("options are not JSON: {e}"))?;
        let Value::Object(map) = value else {
            return Err("options must be a JSON object".into());
        };
        if let Some(models) = map.get("models") {
            let list = models
                .as_array()
                .ok_or("options.models must be an array of strings")?;
            for m in list {
                let name = m
                    .as_str()
                    .ok_or("options.models must be an array of strings")?;
                out.check.models.push(name.to_string());
            }
        }
        out.check.step_budget = optional_u64(&map, "step_budget")?;
        if let Some(max) = optional_u64(&map, "max_bytes")? {
            out.limits.max_bytes = max;
        }
        Ok(out)
    }
}

fn optional_u64(map: &serde_json::Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("options.{key} must be a non-negative integer")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fields() {
        let o = WasmOptions::parse(r#"{"models":["a"],"step_budget":5,"max_bytes":7}"#).unwrap();
        assert_eq!(o.check.models, vec!["a".to_string()]);
        assert_eq!(o.check.step_budget, Some(5));
        assert_eq!(o.check.budget_ms, None);
        assert_eq!(o.limits.max_bytes, 7);
        let d = WasmOptions::parse(r#"{"step_budget":null}"#).unwrap();
        assert_eq!(d.check.step_budget, None);
    }

    #[test]
    fn rejects_bad_fields() {
        assert!(WasmOptions::parse("nope").is_err());
        assert!(WasmOptions::parse("[]").is_err());
        assert!(WasmOptions::parse(r#"{"models":"a"}"#).is_err());
        assert!(WasmOptions::parse(r#"{"models":[1]}"#).is_err());
        assert!(WasmOptions::parse(r#"{"step_budget":-1}"#).is_err());
    }
}
