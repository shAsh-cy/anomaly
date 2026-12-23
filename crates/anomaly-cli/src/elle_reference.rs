//! `anomaly elle-reference`: elle-cli's own list-append test histories,
//! with the results elle-cli's test suite expects, checked by Anomaly's
//! Elle importer and checker, and by the pinned elle-cli. Writes one JSON
//! file with agreement per history and a category for every
//! disagreement.
//!
//! The corpus is `test/test-data` of elle-cli at the commit pinned in
//! `tools/oracles/install-elle.sh`; the case list and per-case options
//! are copied from its `test/elle_cli/elle_cli_test.clj`.

use crate::elle_jvm::{ElleConfig, ElleRun};
use crate::oracles::{ELLE_ABSENT, Elle, ExtStatus};
use anomaly_core::check::{CheckOptions, check};
use anomaly_history::Verdict;
use anomaly_history::elle::{import_edn, import_json};
use anomaly_history::io::{History, Limits};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// List-append cases of `elle_cli_test.clj` and their consistency model
/// (`case-opts`; `strict-serializable` is the suite's default).
pub const CASES: [(&str, &str); 32] = [
    ("paper-example", SS),
    ("list-append-gh-30", "serializable"),
    ("list-append-valid-empty", SS),
    ("list-append-valid-single-append-read", SS),
    ("list-append-valid-multiple-appends", SS),
    ("list-append-valid-different-keys", SS),
    ("list-append-valid-read-empty", SS),
    ("list-append-valid-append-only", SS),
    ("list-append-valid-multiple-processes", SS),
    ("list-append-anomaly-g0-cycle", SS),
    ("list-append-anomaly-g1b-intermediate-read", SS),
    ("list-append-anomaly-g1c-circular-information-flow", SS),
    ("list-append-anomaly-g-single-item", SS),
    ("list-append-anomaly-g2-item", SS),
    ("list-append-anomaly-incompatible-order", SS),
    ("list-append-anomaly-lost-update", SS),
    ("list-append-anomaly-dirty-update", SS),
    ("list-append-anomaly-future-read", SS),
    ("list-append-anomaly-duplicate-elements", SS),
    ("list-append-anomaly-g1a-aborted-read", SS),
    ("list-append-anomaly-internal", SS),
    ("list-append-anomaly-partial-read-diff-processes", SS),
    ("list-append-anomaly-partial-read-single-txn", SS),
    ("list-append-anomaly-append-too-many-partial-read", SS),
    ("list-append-anomaly-append-too-many-partial-read-ext", SS),
    ("list-append-anomaly-partial-read-twice", SS),
    ("list-append-internal-unknown-prefix", SS),
    ("list-append-dirty-update-info-fail", SS),
    ("list-append-model-read-uncommitted", "read-uncommitted"),
    ("list-append-model-snapshot-isolation", "snapshot-isolation"),
    ("list-append-model-read-committed", "read-committed"),
    ("list-append-valid-info-read", SS),
];

const SS: &str = "strict-serializable";

/// Cases of other elle-cli models, which Anomaly does not import (it reads
/// list-append histories only), by model.
pub const OUT_OF_SCOPE: [(&str, usize); 10] = [
    ("rw-register", 28),
    ("cas-register", 7),
    ("bank", 4),
    ("sequential", 4),
    ("mutex", 2),
    ("comments", 1),
    ("counter", 1),
    ("set", 1),
    ("set-full", 1),
    ("long-fork", 1),
];

/// Options.
#[derive(Debug, Clone)]
pub struct RefArgs {
    /// elle-cli's `test/test-data` directory.
    pub corpus: PathBuf,
    /// Output JSON file.
    pub out: PathBuf,
    /// Seconds before an elle-cli run is abandoned.
    pub timeout: u64,
}

/// elle-cli's test data in the source tree `install-elle.sh` keeps.
pub fn default_corpus() -> PathBuf {
    std::env::var_os("HOME")
        .map_or_else(PathBuf::new, PathBuf::from)
        .join(".local/opt/elle-cli/src/test/test-data")
}

/// Anomaly's view of one case.
pub(crate) struct Side {
    pub(crate) file_ops: usize,
    pub(crate) imported_ops: usize,
    pub(crate) verdict: Option<Verdict>,
    pub(crate) classes: Vec<String>,
    per_model: Vec<(String, Verdict)>,
    error: Option<String>,
}

pub(crate) fn verdict_label(v: Option<Verdict>) -> &'static str {
    match v {
        Some(Verdict::Consistent) => "valid",
        Some(Verdict::Inconsistent) => "invalid",
        Some(Verdict::Unknown) => "unknown",
        None => "error",
    }
}

/// Number of operation maps in an Elle EDN or JSON text: `{` outside
/// strings (list-append values hold no maps).
pub fn count_maps(text: &str) -> usize {
    scan_maps(text, |_, _| {})
}

fn scan_maps(text: &str, mut at: impl FnMut(usize, char)) -> usize {
    let (mut n, mut in_str, mut esc) = (0, false, false);
    for (i, c) in text.char_indices() {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, '\\') => esc = true,
                (false, '"') => in_str = false,
                _ => {}
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '{' {
            n += 1;
            at(i, c);
        }
    }
    n
}

/// An Elle history file (`.edn`, or `.json` that is not an Anomaly JSONL
/// history) imported for `anomaly check`; `None` for other files.
pub fn load_elle(path: &Path) -> Option<Result<History>> {
    let ext = path.extension().and_then(|e| e.to_str())?;
    if ext != "edn" && ext != "json" {
        return None;
    }
    let r = crate::check_cmd::read_capped(path).and_then(|text| {
        import(&text, ext == "json").map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
    });
    Some(r)
}

/// The history without `:index` (EDN) or `"index":` (JSON) entries; see
/// [`crate::elle_jvm::without_index`] for why.
pub fn strip_index(text: &str, json: bool) -> String {
    if !json {
        return crate::elle_jvm::without_index(text);
    }
    let key = "\"index\":";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(key) {
        out.push_str(&rest[..at]);
        let after = &rest[at + key.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            out.push_str(key);
            rest = after;
            continue;
        }
        let tail = &after[digits..];
        rest = tail.strip_prefix(',').unwrap_or(tail);
    }
    out.push_str(rest);
    out
}

fn import(text: &str, json: bool) -> Result<History, String> {
    let r = if json {
        import_json(text, &Limits::default())
    } else {
        import_edn(text, &Limits::default())
    };
    r.map_err(|e| e.to_string())
}

fn anomaly_side(text: &str, json: bool, model: &str) -> Side {
    let file_ops = count_maps(text);
    let h = match import(text, json) {
        Ok(h) => h,
        Err(e) => {
            return Side {
                file_ops,
                imported_ops: 0,
                verdict: None,
                classes: Vec::new(),
                per_model: Vec::new(),
                error: Some(e),
            };
        }
    };
    let r = check(&h, &CheckOptions::default());
    let m = r.models.iter().find(|m| m.model == model);
    Side {
        file_ops,
        imported_ops: h.ops.len(),
        verdict: m.map(|m| m.verdict),
        classes: crate::experiment::all_classes(&r),
        per_model: r
            .models
            .iter()
            .map(|m| (m.model.clone(), m.verdict))
            .collect(),
        error: None,
    }
}

impl Side {
    fn to_json(&self) -> Value {
        json!({"file_ops": self.file_ops, "imported_ops": self.imported_ops,
               "verdict": verdict_label(self.verdict), "classes": self.classes,
               "error": self.error})
    }
}

/// Elle's expected verdict word (`valid`, `invalid`, `unknown`).
fn expected_word(v: &Value) -> &'static str {
    match &v["valid?"] {
        Value::Bool(true) => "valid",
        Value::Bool(false) => "invalid",
        _ => "unknown",
    }
}

/// Elle's verdict for each of Anomaly's models, read from Elle's own
/// boundary (`not` and `also-not`), when the suite asked for
/// strict-serializable (every weaker model's anomalies were searched).
fn boundary(expected: &Value, model: &str, side: &Side) -> Option<Vec<Value>> {
    if model != SS || !expected["valid?"].is_boolean() {
        return None;
    }
    let out: Vec<String> = ["not", "also-not"]
        .iter()
        .flat_map(|k| expected[*k].as_array().cloned().unwrap_or_default())
        .filter_map(|x| x.as_str().map(String::from))
        .collect();
    Some(
        side.per_model
            .iter()
            .map(|(m, v)| {
                // Elle's boundary lists leave out the model the case was
                // checked against; its verdict is the case's own.
                let elle = if m == model {
                    expected_word(expected)
                } else if out.contains(m) {
                    "invalid"
                } else {
                    "valid"
                };
                let ours = verdict_label(Some(*v));
                json!({"model": m, "elle": elle, "anomaly": ours, "agree": elle == ours})
            })
            .collect(),
    )
}

fn elle_json(r: Option<&ElleRun>) -> Value {
    r.map_or_else(
        || json!({"status": "not-run", "note": ELLE_ABSENT}),
        |r| {
            json!({"status": r.verdict.status.label(), "anomaly_types": r.verdict.anomalies,
                   "note": r.verdict.note})
        },
    )
}

fn one_case(
    dir: &Path,
    scratch: &Path,
    name: &str,
    model: &str,
    elle: Option<&Elle>,
) -> Result<Value> {
    let (file, json) = if dir.join(format!("{name}.edn")).is_file() {
        (format!("{name}.edn"), false)
    } else {
        (format!("{name}.json"), true)
    };
    let path = dir.join(&file);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let res = dir.join(format!("{name}-result.json"));
    let expected: Value = serde_json::from_str(
        &std::fs::read_to_string(&res).with_context(|| format!("reading {}", res.display()))?,
    )?;
    let ours = anomaly_side(&text, json, model);
    let args: Vec<String> = ["--model", "list-append", "--consistency-models", model]
        .iter()
        .map(ToString::to_string)
        .collect();
    let pinned = elle.map(|e| e.check_file(&path, &args));
    let dense = elle.map(|e| {
        let p = scratch.join(&file);
        match std::fs::write(&p, strip_index(&text, json)) {
            Ok(()) => e.check_file(&p, &args),
            Err(err) => ElleRun::failed(
                ExtStatus::Error,
                format!("writing {}: {err}", p.display()),
                0.0,
            ),
        }
    });
    let want = expected_word(&expected);
    let (category, note) = crate::elle_reference_class::classify(name, want, &ours);
    Ok(json!({
        "case": name, "file": file, "model": model,
        "expected": {"valid": want, "anomaly_types": expected["anomaly-types"],
                     "not": expected["not"], "also_not": expected["also-not"]},
        "elle_pinned": elle_json(pinned.as_ref()),
        "elle_pinned_without_index": elle_json(dense.as_ref()),
        "anomaly": ours.to_json(),
        "agree": verdict_label(ours.verdict) == want,
        "per_model": boundary(&expected, model, &ours),
        "category": category, "note": note,
    }))
}

/// `anomaly elle-reference`.
pub fn run(a: &RefArgs) -> Result<i32> {
    if !a.corpus.is_dir() {
        bail!(
            "{} is not a directory (run tools/oracles/install-elle.sh)",
            a.corpus.display()
        );
    }
    let scratch = std::env::temp_dir().join(format!("anomaly-elle-ref-{}", std::process::id()));
    let elle = Elle::find(&scratch).map(|e| {
        e.with_config(ElleConfig {
            timeout: Duration::from_secs(a.timeout),
            ..ElleConfig::from_env()
        })
    });
    std::fs::create_dir_all(&scratch)?;
    let mut cases = Vec::new();
    for (name, model) in CASES {
        let v = one_case(&a.corpus, &scratch, name, model, elle.as_ref())?;
        let s = |k: &str, f: &str| v[k][f].as_str().unwrap_or("-").to_string();
        println!(
            "{name:<54} {model:<20} elle={:<8} pinned={:<8} dense={:<8} anomaly={:<8} {}",
            s("expected", "valid"),
            s("elle_pinned", "status"),
            s("elle_pinned_without_index", "status"),
            s("anomaly", "verdict"),
            v["category"].as_str().unwrap_or("")
        );
        cases.push(v);
    }
    let summary = crate::elle_reference_class::summary(&cases);
    let v = json!({
        "generated_by": format!("anomaly elle-reference --timeout {}", a.timeout),
        "corpus": "elle-cli test/test-data and test/elle_cli/elle_cli_test.clj at the commit below",
        "elle": elle.as_ref().map_or_else(|| ELLE_ABSENT.to_string(), Elle::version),
        "elle_config": elle.as_ref().map(|e| e.config().to_json()),
        "summary": summary,
        "out_of_scope": OUT_OF_SCOPE.iter().map(|(m, n)| json!({"model": m, "cases": n})).collect::<Vec<_>>(),
        "cases": cases,
    });
    drop(elle);
    let _ = std::fs::remove_dir_all(&scratch);
    if let Some(d) = a.out.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&a.out, serde_json::to_string_pretty(&v)? + "\n")
        .with_context(|| format!("writing {}", a.out.display()))?;
    println!("{}", serde_json::to_string(&v["summary"])?);
    Ok(0)
}
