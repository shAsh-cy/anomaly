//! Run directory retention: keep at most the last N runs and a total size
//! cap, enforced when a run starts. A run also stops once its own history
//! reaches the size cap (`worker.rs`).

use crate::error::RunnerError;
use std::path::{Path, PathBuf};

/// Retention limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    /// Runs kept, including the one starting.
    pub max_runs: usize,
    /// Total bytes of kept runs.
    pub max_bytes: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Retention {
            max_runs: 20,
            max_bytes: 2 * 1024 * 1024 * 1024,
        }
    }
}

fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(_) => e.metadata().map_or(0, |m| m.len()),
            Err(_) => 0,
        })
        .sum()
}

/// Remove the oldest run directories in `runs` (names sort by start time;
/// `budget` is never touched) until one more run fits within `r`. Returns
/// the removed paths.
pub fn prune(runs: &Path, r: Retention) -> Result<Vec<PathBuf>, RunnerError> {
    let rd = match std::fs::read_dir(runs) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(RunnerError::Io(e.to_string())),
    };
    let mut dirs: Vec<(PathBuf, u64)> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != "budget")
        .map(|e| (e.path(), dir_size(&e.path())))
        .collect();
    dirs.sort();
    let mut total: u64 = dirs.iter().map(|d| d.1).sum();
    let mut removed = Vec::new();
    let mut i = 0;
    while i < dirs.len() && (dirs.len() - i >= r.max_runs.max(1) || total > r.max_bytes) {
        let (p, size) = &dirs[i];
        std::fs::remove_dir_all(p).map_err(|e| RunnerError::Io(format!("{}: {e}", p.display())))?;
        total -= size;
        removed.push(p.clone());
        i += 1;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_newest() {
        let root = std::env::temp_dir().join(format!("anomaly-ret-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            prune(&root, Retention::default()).unwrap(),
            Vec::<PathBuf>::new()
        );
        for i in 0..5 {
            let d = root.join(format!("2026121{i}T000000Z-pg"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("history.jsonl"), vec![b'x'; 100]).unwrap();
        }
        std::fs::create_dir_all(root.join("budget")).unwrap();
        let gone = prune(
            &root,
            Retention {
                max_runs: 3,
                max_bytes: u64::MAX,
            },
        )
        .unwrap();
        assert_eq!(gone.len(), 3);
        assert!(gone[0].ends_with("20261210T000000Z-pg"));
        assert!(root.join("budget").exists());
        let gone = prune(
            &root,
            Retention {
                max_runs: 20,
                max_bytes: 150,
            },
        )
        .unwrap();
        assert_eq!(gone.len(), 1);
        assert!(root.join("20261214T000000Z-pg").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
