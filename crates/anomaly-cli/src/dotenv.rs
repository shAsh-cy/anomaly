//! A tiny `.env` reader: `KEY=VALUE` lines, `#` comments, optional
//! `export ` prefix and matching quotes. Values are never printed.

use std::path::{Path, PathBuf};

/// Parse `.env` text into pairs. Malformed lines are skipped and their
/// line numbers returned (never their content, which may be a secret).
pub fn parse(text: &str) -> (Vec<(String, String)>, Vec<usize>) {
    let mut pairs = Vec::new();
    let mut bad = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((k, v)) = line.split_once('=') else {
            bad.push(i + 1);
            continue;
        };
        let k = k.trim();
        if k.is_empty() || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            bad.push(i + 1);
            continue;
        }
        let v = v.trim();
        let v = ['"', '\'']
            .iter()
            .find_map(|q| v.strip_prefix(*q).and_then(|s| s.strip_suffix(*q)))
            .unwrap_or(v);
        pairs.push((k.to_string(), v.to_string()));
    }
    (pairs, bad)
}

/// The repository root: the nearest ancestor of `start` holding `.git`.
pub fn repo_root(start: &Path) -> PathBuf {
    start
        .ancestors()
        .find(|p| p.join(".git").exists())
        .unwrap_or(start)
        .to_path_buf()
}

/// Load `root/.env` as settings read by [`var`], without overriding
/// variables already set in the environment. Returns the malformed line numbers.
pub fn load(root: &Path) -> Vec<usize> {
    let Ok(text) = std::fs::read_to_string(root.join(".env")) else {
        return Vec::new();
    };
    let (pairs, bad) = parse(&text);
    for (k, v) in pairs {
        if std::env::var_os(&k).is_none() {
            set(&k, &v);
        }
    }
    bad
}

fn set(k: &str, v: &str) {
    // `std::env::set_var` is `unsafe` in edition 2024 and unsafe code is
    // forbidden, so values are kept in a process-wide table instead.
    if let Ok(mut m) = OVERRIDES.lock() {
        m.push((k.to_string(), v.to_string()));
    }
}

static OVERRIDES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Read a setting: the process environment first, then `.env`.
pub fn var(k: &str) -> Option<String> {
    if let Ok(v) = std::env::var(k) {
        return Some(v);
    }
    OVERRIDES.lock().ok().and_then(|m| {
        m.iter()
            .rev()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let (p, bad) = parse("# c\n\nA=1\nexport B = \"two words\"\nC='x=y'\nnot a pair\n=v\nD=\n");
        assert_eq!(
            p,
            vec![
                ("A".into(), "1".into()),
                ("B".into(), "two words".into()),
                ("C".into(), "x=y".into()),
                ("D".into(), String::new()),
            ]
        );
        assert_eq!(bad, vec![6, 7]);
    }

    #[test]
    fn loads_without_overriding() {
        let d = std::env::temp_dir().join(format!("anomaly-env-{}", std::process::id()));
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(
            d.join(".env"),
            "ANOMALY_TEST_ONLY_VAR=hello\nPATH=nope\nbad\n",
        )
        .unwrap();
        assert_eq!(repo_root(&d.join("sub")), d);
        assert_eq!(load(&d), vec![3]);
        assert_eq!(var("ANOMALY_TEST_ONLY_VAR").as_deref(), Some("hello"));
        assert_ne!(var("PATH").as_deref(), Some("nope"));
        assert_eq!(load(&d.join("missing")), Vec::<usize>::new());
        let _ = std::fs::remove_dir_all(&d);
    }
}
