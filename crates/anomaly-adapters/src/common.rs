//! Helpers shared by every adapter: table-name validation, trace encoding,
//! power-of-two weights, exact sums of weights and credential redaction.

use anomaly_history::{Token, Trace};
use anomaly_target::TargetError;

/// Longest allowed table-name suffix after `anomaly_`.
const MAX_SUFFIX: usize = 40;

/// Largest accepted weight exponent (ADR 0013): `w = 2^wbit` is a
/// `BIGINT`, and the weights of one group sum to less than `2^63`.
pub const MAX_WBIT: u32 = anomaly_history::MAX_WBIT;

/// Whether `name` matches `^anomaly_[a-z0-9_]{1,40}$`.
pub fn valid_table_name(name: &str) -> bool {
    name.strip_prefix("anomaly_").is_some_and(|rest| {
        !rest.is_empty()
            && rest.len() <= MAX_SUFFIX
            && rest
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// The workload tables of a run, in header order, with the indexed subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    tables: Vec<String>,
    indexed: Vec<bool>,
}

impl Schema {
    /// Validate table names (from the history header) and the indexed subset.
    pub fn new(tables: &[String], indexed: &[String]) -> Result<Self, TargetError> {
        if tables.is_empty() {
            return Err(TargetError::Unsupported("no tables".into()));
        }
        for t in tables.iter().chain(indexed) {
            if !valid_table_name(t) {
                return Err(TargetError::Unsupported(format!(
                    "invalid table name {t:?}"
                )));
            }
        }
        if let Some(t) = indexed.iter().find(|t| !tables.contains(t)) {
            return Err(TargetError::Unsupported(format!(
                "indexed table {t:?} not in tables"
            )));
        }
        Ok(Schema {
            tables: tables.to_vec(),
            indexed: tables.iter().map(|t| indexed.contains(t)).collect(),
        })
    }

    /// Table names in header order.
    pub fn tables(&self) -> &[String] {
        &self.tables
    }

    /// Name of table `tbl`, if the index is in range.
    pub fn table(&self, tbl: u16) -> Option<&str> {
        self.tables.get(usize::from(tbl)).map(String::as_str)
    }

    /// Whether `name` carries the `attr` index.
    pub fn is_indexed(&self, name: &str) -> bool {
        self.tables
            .iter()
            .zip(&self.indexed)
            .any(|(t, &ix)| ix && t == name)
    }

    /// Validate a list of names passed to `init` or `teardown`.
    pub fn check_names(names: &[String]) -> Result<(), TargetError> {
        match names.iter().find(|n| !valid_table_name(n)) {
            Some(n) => Err(TargetError::Unsupported(format!(
                "invalid table name {n:?}"
            ))),
            None => Ok(()),
        }
    }
}

/// Encode a trace as stored in the database: comma-separated tokens.
pub fn format_trace(trace: &[Token]) -> String {
    let mut s = String::new();
    for (i, t) in trace.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&t.to_string());
    }
    s
}

/// Decode a stored trace. The empty string is the empty trace.
pub fn parse_trace(s: &str) -> Result<Trace, String> {
    if s.is_empty() {
        return Ok(Vec::new());
    }
    s.split(',')
        .map(|p| {
            p.parse::<Token>()
                .map_err(|_| format!("malformed trace {s:?}"))
        })
        .collect()
}

/// `2^wbit` as a `BIGINT`, or `None` above [`MAX_WBIT`].
pub fn weight(wbit: u32) -> Option<i64> {
    (wbit <= MAX_WBIT).then(|| 1i64 << wbit)
}

/// Sum non-negative decimal integers exactly, as a decimal string. Each
/// part is one weight or one database-computed sum; the total is kept in
/// 128 bits so that a sum at or above `2^63` (which the checker reports)
/// is recorded as returned instead of failing the transaction.
pub fn sum_weights<'a>(parts: impl IntoIterator<Item = &'a str>) -> Result<String, String> {
    let mut acc: u128 = 0;
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("not a decimal integer: {p:?}"));
        }
        let v: u128 = p
            .parse()
            .map_err(|_| format!("weight out of range: {p:?}"))?;
        acc = acc
            .checked_add(v)
            .ok_or_else(|| format!("sum out of range at {p:?}"))?;
    }
    Ok(acc.to_string())
}

/// `2^wbit` as a decimal string for `wbit` at most 127, empty above. Kept
/// for the serial checker in the CLI; adapters bind [`weight`].
pub fn pow2_decimal(wbit: u32) -> String {
    1u128
        .checked_shl(wbit)
        .map_or_else(String::new, |v| v.to_string())
}

/// Former name of [`sum_weights`], kept for callers outside this crate.
pub fn sum_decimals<'a>(parts: impl IntoIterator<Item = &'a str>) -> Result<String, String> {
    sum_weights(parts)
}

/// Remove credentials from driver error text before it is recorded:
/// userinfo in URLs, `password=...`, bearer tokens and `authToken=...`.
pub fn redact(text: &str) -> String {
    let mut out = redact_userinfo(text);
    for key in ["password=", "authToken=", "token=", "Bearer "] {
        out = redact_after(&out, key);
    }
    out
}

fn redact_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("://") {
        out.push_str(&rest[..pos + 3]);
        rest = &rest[pos + 3..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '/' || c == '"' || c == '\'')
            .unwrap_or(rest.len());
        if let Some(at) = rest[..end].rfind('@') {
            out.push_str("***");
            rest = &rest[at..];
        }
    }
    out.push_str(rest);
    out
}

fn redact_after(text: &str, key: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(key) {
        out.push_str(&rest[..pos + key.len()]);
        rest = &rest[pos + key.len()..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '&' || c == '"' || c == '\'' || c == ',')
            .unwrap_or(rest.len());
        if end > 0 {
            out.push_str("***");
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Whether a host name or address refers to this machine.
pub fn is_local_host(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    h.eq_ignore_ascii_case("localhost")
        || h.parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_names() {
        assert!(valid_table_name("anomaly_t0"));
        assert!(valid_table_name("anomaly_t0_ix"));
        assert!(!valid_table_name("anomaly_"));
        assert!(!valid_table_name("anomaly_T0"));
        assert!(!valid_table_name("t0"));
        assert!(!valid_table_name("anomaly_t0; drop table x"));
        assert!(!valid_table_name(&format!("anomaly_{}", "a".repeat(41))));
        assert!(valid_table_name(&format!("anomaly_{}", "a".repeat(40))));
    }

    #[test]
    fn schema() {
        let t = vec!["anomaly_a".to_string(), "anomaly_b".to_string()];
        let s = Schema::new(&t, &t[1..]).unwrap();
        assert_eq!(s.table(1), Some("anomaly_b"));
        assert_eq!(s.table(2), None);
        assert!(s.is_indexed("anomaly_b"));
        assert!(!s.is_indexed("anomaly_a"));
        assert_eq!(s.tables().len(), 2);
        assert!(Schema::new(&[], &[]).is_err());
        assert!(Schema::new(&["x".into()], &[]).is_err());
        assert!(Schema::new(&t[..1], &t[1..]).is_err());
        assert!(Schema::check_names(&t).is_ok());
        assert!(Schema::check_names(&["bad".into()]).is_err());
    }

    #[test]
    fn traces() {
        assert_eq!(format_trace(&[1, 2, 30]), "1,2,30");
        assert_eq!(format_trace(&[]), "");
        assert_eq!(parse_trace("1,2,30").unwrap(), vec![1, 2, 30]);
        assert_eq!(parse_trace("").unwrap(), Vec::<u64>::new());
        assert!(parse_trace("1,,2").is_err());
        assert!(parse_trace("x").is_err());
    }

    #[test]
    fn weights_and_sums() {
        assert_eq!(weight(0), Some(1));
        assert_eq!(weight(10), Some(1024));
        assert_eq!(weight(62), Some(4_611_686_018_427_387_904));
        assert_eq!(weight(63), None);
        assert_eq!(sum_weights(["1", "2", "1024"]).unwrap(), "1027");
        assert_eq!(sum_weights([]).unwrap(), "0");
        assert_eq!(
            sum_weights(["4611686018427387904", "4611686018427387904"]).unwrap(),
            "9223372036854775808"
        );
        assert!(sum_weights(["-1"]).is_err());
        assert!(sum_weights([""]).is_err());
        assert!(sum_weights(["1".repeat(40).as_str()]).is_err());
        assert!(sum_weights(["340282366920938463463374607431768211455", "1"]).is_err());
        assert_eq!(sum_weights(["0", "00"]).unwrap(), "0");
        assert_eq!(pow2_decimal(62), "4611686018427387904");
        assert_eq!(pow2_decimal(128), "");
        assert_eq!(sum_decimals(["1", "2"]).unwrap(), "3");
    }

    #[test]
    fn redaction() {
        let s = redact("failed postgres://alice:s3cret@db.example/x?password=hunter2&a=1");
        assert!(!s.contains("s3cret") && !s.contains("hunter2") && !s.contains("alice"));
        assert!(s.contains("db.example"));
        let b = redact("header Bearer abc.def ok, authToken=xyz");
        assert!(!b.contains("abc.def") && !b.contains("xyz"));
        assert_eq!(redact("plain error"), "plain error");
        assert_eq!(redact("http://host/path"), "http://host/path");
    }

    #[test]
    fn hosts_and_urls() {
        assert!(is_local_host("localhost"));
        assert!(is_local_host("127.0.0.1"));
        assert!(is_local_host("[::1]"));
        assert!(!is_local_host("db.example.com"));
    }
}
