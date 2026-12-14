//! Checks made before any connection: `.env` must not be tracked by git.

use std::path::Path;
use std::process::{Command, Stdio};

/// Whether `.env` in `repo` is tracked by git. A missing git or a
/// directory outside a repository counts as untracked.
pub fn env_tracked(repo: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["ls-files", "--error-unmatch", ".env"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(ok.success(), "git {args:?}");
    }

    #[test]
    fn detects_tracked_env() {
        let d = std::env::temp_dir().join(format!("anomaly-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(!env_tracked(&d));
        git(&d, &["init", "-q"]);
        std::fs::write(d.join(".env"), "X=1\n").unwrap();
        assert!(!env_tracked(&d));
        git(&d, &["add", ".env"]);
        assert!(env_tracked(&d));
        let _ = std::fs::remove_dir_all(&d);
    }
}
