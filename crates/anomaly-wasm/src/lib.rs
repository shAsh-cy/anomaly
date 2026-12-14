//! WebAssembly entry point used by the web worker.
//!
//! Every export takes and returns strings so the JavaScript side needs no
//! generated glue beyond `wasm-bindgen`'s string passing. Results are either
//! a report (`anomaly_history::Report` as JSON) or an error object:
//!
//! ```json
//! {"error":{"kind":"malformed"|"too-large"|"limit"|"unsupported"|"unavailable","line":N,"message":"..."}}
//! ```
//!
//! The WASM build has no clock, so the cycle-search budget is a step count
//! (`CheckOptions::step_budget`), never wall time.
#![forbid(unsafe_code)]

mod format;
mod options;

use anomaly_core::check::check as run_check;
use anomaly_history::io::{ParseError, read_history};
use format::{InputFormat, detect};
use options::WasmOptions;
use wasm_bindgen::prelude::wasm_bindgen;

/// Error categories returned to the worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Not a valid history (bad JSON, bad shape, missing header).
    Malformed,
    /// Input larger than the size cap.
    TooLarge,
    /// Another input limit was exceeded (line length, list length).
    Limit,
    /// A recognised format this build cannot read yet.
    Unsupported,
    /// A feature this build does not provide yet.
    Unavailable,
}

impl ErrorKind {
    fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Malformed => "malformed",
            ErrorKind::TooLarge => "too-large",
            ErrorKind::Limit => "limit",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Unavailable => "unavailable",
        }
    }
}

/// Serialise an error object. `line` is 1-based, 0 when not tied to a line.
pub fn error_json(kind: ErrorKind, line: u64, message: &str) -> String {
    serde_json::json!({
        "error": { "kind": kind.as_str(), "line": line, "message": message }
    })
    .to_string()
}

fn parse_error_json(e: &ParseError) -> String {
    // The line travels in its own field, so messages omit the "line N:" prefix.
    match e {
        ParseError::MissingHeader => error_json(ErrorKind::Malformed, 1, &e.to_string()),
        ParseError::Limit { line, what } if *what == "file size" => error_json(
            ErrorKind::TooLarge,
            *line,
            &format!("limit exceeded: {what}"),
        ),
        ParseError::Limit { line, what } => {
            error_json(ErrorKind::Limit, *line, &format!("limit exceeded: {what}"))
        }
        ParseError::Malformed { line, msg } | ParseError::Io { line, msg } => {
            error_json(ErrorKind::Malformed, *line, msg)
        }
    }
}

/// Check a history and return the report as JSON, or an error object.
///
/// `options_json` is an object with optional fields `models` (array of
/// model names), `step_budget` (search steps) and `max_bytes` (size cap).
/// An empty string means defaults.
pub fn check_str(input: &str, options_json: &str) -> String {
    let opts = match WasmOptions::parse(options_json) {
        Ok(o) => o,
        Err(msg) => return error_json(ErrorKind::Malformed, 0, &msg),
    };
    if input.len() as u64 > opts.limits.max_bytes {
        return error_json(
            ErrorKind::TooLarge,
            0,
            &format!(
                "input is {} bytes, the cap is {} bytes",
                input.len(),
                opts.limits.max_bytes
            ),
        );
    }
    let parsed = match detect(input) {
        InputFormat::Jsonl => read_history(input, &opts.limits).map_err(|e| parse_error_json(&e)),
        InputFormat::ElleEdn => {
            anomaly_history::elle::import_edn(input, &opts.limits).map_err(|e| elle_error_json(&e))
        }
        InputFormat::ElleJson => {
            anomaly_history::elle::import_json(input, &opts.limits).map_err(|e| elle_error_json(&e))
        }
    };
    let history = match parsed {
        Ok(h) => h,
        Err(json) => return json,
    };
    let report = run_check(&history, &opts.check);
    serde_json::to_string(&report).unwrap_or_else(|e| {
        error_json(
            ErrorKind::Malformed,
            0,
            &format!("could not encode report: {e}"),
        )
    })
}

/// Narrate one anomaly of a report as plain text, or return an error object.
pub fn narrate_str(report_json: &str, id: u32) -> String {
    let report: anomaly_history::Report = match serde_json::from_str(report_json) {
        Ok(r) => r,
        Err(e) => return error_json(ErrorKind::Malformed, 0, &format!("not a report: {e}")),
    };
    match anomaly_core::narrate(&report, id) {
        Some(text) => serde_json::to_string(&text).unwrap_or_default(),
        None => error_json(ErrorKind::Malformed, 0, &format!("no anomaly with id {id}")),
    }
}

/// Map an Elle import error to an error object.
fn elle_error_json(e: &anomaly_history::elle::ElleError) -> String {
    use anomaly_history::elle::ElleError;
    match e {
        ElleError::Syntax { line, msg } => error_json(ErrorKind::Malformed, *line, msg),
        ElleError::Limit { what } => {
            error_json(ErrorKind::Limit, 0, &format!("limit exceeded: {what}"))
        }
        other => error_json(ErrorKind::Malformed, 0, &other.to_string()),
    }
}

/// `wasm-bindgen` export of [`check_str`].
#[wasm_bindgen]
pub fn check(input: &str, options_json: &str) -> String {
    check_str(input, options_json)
}

/// `wasm-bindgen` export of [`narrate_str`].
#[wasm_bindgen]
pub fn narrate(report_json: &str, id: u32) -> String {
    narrate_str(report_json, id)
}

/// Version of this build's report format.
#[wasm_bindgen]
pub fn report_version() -> u32 {
    anomaly_history::REPORT_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str =
        r#"{"v":1,"workload":"d","tables":["t"],"indexed":[],"target":"x","seed":1}"#;
    const OP: &str = r#"{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{"f":"ap","tbl":0,"id":1,"tok":5}]}"#;

    fn kind(out: &str) -> Option<String> {
        let v: serde_json::Value = serde_json::from_str(out).ok()?;
        v.get("error")?.get("kind")?.as_str().map(str::to_string)
    }

    fn line(out: &str) -> Option<u64> {
        let v: serde_json::Value = serde_json::from_str(out).ok()?;
        v.get("error")?.get("line")?.as_u64()
    }

    #[test]
    fn checks_a_valid_history() {
        let input = format!("{HEADER}\n{OP}\n");
        let out = check(&input, "");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(v["counts"]["ops"], 1);
        assert!(v.get("error").is_none());
    }

    #[test]
    fn passes_models_and_budget() {
        let input = format!("{HEADER}\n{OP}\n");
        let out = check(&input, r#"{"models":["serializable"],"step_budget":10}"#);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["models"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn reports_malformed_with_line() {
        let input = format!("{HEADER}\n{OP}\n{{nope\n");
        let out = check(&input, "{}");
        assert_eq!(kind(&out).as_deref(), Some("malformed"));
        assert_eq!(line(&out), Some(3));
        assert!(!out.contains("line 3:"));
        assert_eq!(kind(&check("", "")).as_deref(), Some("malformed"));
    }

    #[test]
    fn reports_too_large_and_limit() {
        let input = format!("{HEADER}\n{OP}\n");
        let out = check(&input, r#"{"max_bytes":10}"#);
        assert_eq!(kind(&out).as_deref(), Some("too-large"));
        let long = format!("{HEADER}\n{}\n", " ".repeat(2 * 1024 * 1024) + OP);
        assert_eq!(kind(&check(&long, "")).as_deref(), Some("limit"));
    }

    #[test]
    fn rejects_bad_options() {
        let out = check(HEADER, "[1]");
        assert_eq!(kind(&out).as_deref(), Some("malformed"));
        assert_eq!(line(&out), Some(0));
    }

    #[test]
    fn imports_elle_inputs() {
        // A complete append and read in EDN.
        let edn = concat!(
            "{:type :invoke, :f :txn, :value [[:append 1 2]], :process 0, :index 0}\n",
            "{:type :ok, :f :txn, :value [[:append 1 2]], :process 0, :index 1}\n",
            "{:type :invoke, :f :txn, :value [[:r 1 nil]], :process 1, :index 2}\n",
            "{:type :ok, :f :txn, :value [[:r 1 [2]]], :process 1, :index 3}\n",
        );
        let out = check(edn, "");
        assert_eq!(kind(&out), None, "{out}");
        let rep: anomaly_history::Report = serde_json::from_str(&out).unwrap();
        assert_eq!(rep.anomalies.len(), 0);
        let bad = "{:type :invoke, :f :txn, :value [[:append 1";
        assert_eq!(kind(&check(bad, "")).as_deref(), Some("malformed"));
    }

    #[test]
    fn narrates_from_a_report() {
        assert_eq!(kind(&narrate("{}", 0)).as_deref(), Some("malformed"));
        let rep = check(&format!("{HEADER}\n{OP}\n"), "");
        assert_eq!(kind(&narrate(&rep, 99)).as_deref(), Some("malformed"));
        assert_eq!(report_version(), anomaly_history::REPORT_VERSION);
    }
}
