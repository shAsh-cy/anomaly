//! Input format detection. Only the first non-blank line is inspected.

/// Recognised input formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputFormat {
    /// Anomaly JSONL (header line, then one operation per line).
    Jsonl,
    /// Jepsen/Elle EDN, one map per line or a vector of maps.
    ElleEdn,
    /// elle-cli JSON: one Jepsen operation object per line, or an array.
    ElleJson,
}

/// Guess the format of `input`. Anything not recognised as Elle is treated
/// as JSONL, so the JSONL reader reports the precise error.
pub fn detect(input: &str) -> InputFormat {
    let Some(first) = input.lines().map(str::trim).find(|l| !l.is_empty()) else {
        return InputFormat::Jsonl;
    };
    if first.starts_with("{:") || first.starts_with("[{:") || first.starts_with("({:") {
        return InputFormat::ElleEdn;
    }
    if first.starts_with('[') {
        return InputFormat::ElleJson;
    }
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(first)
        && map.contains_key("value")
        && map.contains_key("type")
        && !map.contains_key("workload")
    {
        return InputFormat::ElleJson;
    }
    InputFormat::Jsonl
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_formats() {
        assert_eq!(detect(""), InputFormat::Jsonl);
        assert_eq!(detect("\n  \n{\"v\":1}"), InputFormat::Jsonl);
        assert_eq!(detect("{:type :ok}"), InputFormat::ElleEdn);
        assert_eq!(detect("[{:type :ok}]"), InputFormat::ElleEdn);
        assert_eq!(detect("[{\"type\":\"ok\"}]"), InputFormat::ElleJson);
        assert_eq!(
            detect("{\"type\":\"ok\",\"value\":[]}"),
            InputFormat::ElleJson
        );
        assert_eq!(detect("not json"), InputFormat::Jsonl);
    }
}
