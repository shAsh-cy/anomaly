//! Helpers shared by every adapter: table-name validation, trace encoding,
//! exact power-of-two weights, decimal sums and credential redaction.

use anomaly_history::{Token, Trace};
use anomaly_target::TargetError;
use std::fmt::Write as _;

/// Longest allowed table-name suffix after `anomaly_`.
const MAX_SUFFIX: usize = 40;

/// Largest accepted weight exponent. `2^400000` has about 120,000 decimal
/// digits, below PostgreSQL's NUMERIC limit of 131,072 integer digits.
pub const MAX_WBIT: u32 = 400_000;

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

/// `2^wbit` as an exact decimal string.
pub fn pow2_decimal(wbit: u32) -> String {
    // Little-endian base 10^9 limbs.
    let mut limbs: Vec<u64> = vec![1];
    let mut left = wbit;
    while left > 0 {
        let step = left.min(29);
        left -= step;
        let mut carry = 0u64;
        for l in &mut limbs {
            let v = (*l << step) + carry;
            *l = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            limbs.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    }
    limbs_to_string(&limbs)
}

fn limbs_to_string(limbs: &[u64]) -> String {
    let mut out = String::new();
    for (i, l) in limbs.iter().rev().enumerate() {
        if i == 0 {
            out.push_str(&l.to_string());
        } else {
            let _ = write!(out, "{l:09}");
        }
    }
    out
}

/// Sum non-negative decimal integer strings exactly.
pub fn sum_decimals<'a>(parts: impl IntoIterator<Item = &'a str>) -> Result<String, String> {
    let mut acc: Vec<u8> = vec![0]; // little-endian digits
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("not a decimal integer: {p:?}"));
        }
        let digits: Vec<u8> = p.bytes().rev().map(|b| b - b'0').collect();
        if digits.len() > acc.len() {
            acc.resize(digits.len(), 0);
        }
        let mut carry = 0u8;
        for (i, a) in acc.iter_mut().enumerate() {
            let v = *a + digits.get(i).copied().unwrap_or(0) + carry;
            *a = v % 10;
            carry = v / 10;
        }
        if carry > 0 {
            acc.push(carry);
        }
    }
    while acc.len() > 1 && acc.last() == Some(&0) {
        acc.pop();
    }
    Ok(acc.iter().rev().map(|d| char::from(b'0' + d)).collect())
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

/// Host part of an `http(s)://` or `libsql://` URL, without port or userinfo.
pub fn url_host(url: &str) -> Option<&str> {
    let after = url.split_once("://")?.1;
    let authority = after.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if let Some(v6) = hostport.strip_prefix('[') {
        return v6.split_once(']').map(|(h, _)| h);
    }
    let host = hostport.split(':').next()?;
    (!host.is_empty()).then_some(host)
}

/// Require TLS for any non-local HTTP endpoint. Returns whether the
/// endpoint is hosted (not on this machine).
pub fn check_http_url(url: &str) -> Result<bool, TargetError> {
    let host = url_host(url).ok_or_else(|| TargetError::Connection("malformed URL".into()))?;
    let local = is_local_host(host);
    let secure = url.starts_with("https://") || url.starts_with("libsql://");
    if !(secure || local && url.starts_with("http://")) {
        return Err(TargetError::InsecureEndpoint);
    }
    Ok(!local)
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
        assert_eq!(pow2_decimal(0), "1");
        assert_eq!(pow2_decimal(10), "1024");
        assert_eq!(pow2_decimal(64), "18446744073709551616");
        assert_eq!(pow2_decimal(100), "1267650600228229401496703205376");
        assert_eq!(sum_decimals(["1", "2", "1024"]).unwrap(), "1027");
        assert_eq!(sum_decimals([]).unwrap(), "0");
        assert_eq!(
            sum_decimals(["18446744073709551616", "18446744073709551616"]).unwrap(),
            pow2_decimal(65)
        );
        assert!(sum_decimals(["-1"]).is_err());
        assert!(sum_decimals([""]).is_err());
        assert_eq!(sum_decimals(["0", "00"]).unwrap(), "0");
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
        assert_eq!(url_host("https://u:p@h.example:443/x"), Some("h.example"));
        assert_eq!(url_host("http://[::1]:8080/"), Some("::1"));
        assert_eq!(url_host("nope"), None);
        assert!(!check_http_url("http://127.0.0.1:9/").unwrap());
        assert!(check_http_url("https://x.example/").unwrap());
        assert!(check_http_url("libsql://db-org.turso.io").unwrap());
        assert!(matches!(
            check_http_url("http://x.example/"),
            Err(TargetError::InsecureEndpoint)
        ));
        assert!(check_http_url("garbage").is_err());
    }
}
