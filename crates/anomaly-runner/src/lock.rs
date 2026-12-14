//! An exclusive lock file per budget ledger, held for a whole run, so two
//! runs against the same target cannot each spend the full budget.

use crate::error::RunnerError;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// A held lock: the file exists, created by this process, and is removed
/// on drop.
#[derive(Debug)]
pub struct LockFile {
    path: PathBuf,
    token: String,
}

/// Contents of a lock file: the holder's pid and a per-acquisition token.
fn contents(token: &str) -> String {
    format!("{}\n{token}\n", std::process::id())
}

fn holder_pid(text: &str) -> Option<u32> {
    text.lines().next()?.trim().parse().ok()
}

/// Whether process `pid` is alive. `None` when this platform cannot tell.
fn alive(pid: u32) -> Option<bool> {
    if pid == std::process::id() {
        return Some(true);
    }
    if cfg!(target_os = "linux") {
        Some(Path::new("/proc").join(pid.to_string()).exists())
    } else {
        None
    }
}

impl LockFile {
    /// Take the lock at `path`. A lock left by a process that is gone is
    /// taken over; a live holder, or one whose state cannot be checked,
    /// is a refusal naming the file.
    pub fn acquire(path: &Path) -> Result<Self, RunnerError> {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let token = format!("{nanos}-{n}");
        let io =
            |e: std::io::Error| RunnerError::Io(format!("budget lock {}: {e}", path.display()));
        for _ in 0..2 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
            {
                Ok(mut f) => {
                    f.write_all(contents(&token).as_bytes()).map_err(io)?;
                    return Ok(LockFile {
                        path: path.to_path_buf(),
                        token,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(io(e)),
            }
            let text = match std::fs::read_to_string(path) {
                Ok(t) => t,
                // Released between the two calls: try again.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(io(e)),
            };
            match holder_pid(&text).map(|p| (p, alive(p))) {
                Some((_, Some(false))) => {
                    // The holder died without releasing; take it over.
                    let _ = std::fs::remove_file(path);
                }
                Some((pid, _)) => {
                    return Err(RunnerError::Budget(format!(
                        "another run (pid {pid}) holds the budget lock {}; wait for it to \
                         finish, or remove the file if that process is gone",
                        path.display()
                    )));
                }
                None => {
                    return Err(RunnerError::Budget(format!(
                        "unreadable budget lock {}; remove it if no run is active",
                        path.display()
                    )));
                }
            }
        }
        Err(RunnerError::Budget(format!(
            "could not take the budget lock {}",
            path.display()
        )))
    }
}

impl Drop for LockFile {
    fn drop(&mut self) {
        // Remove only our own lock, never one taken over by another run.
        if std::fs::read_to_string(&self.path).is_ok_and(|t| t == contents(&self.token)) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anomaly-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn exclusive_and_released() {
        let base = dir("excl");
        let path = base.join("t.lock");
        let first = LockFile::acquire(&path).unwrap();
        let msg = LockFile::acquire(&path).unwrap_err().to_string();
        assert!(
            msg.contains("holds the budget lock") && msg.contains("t.lock"),
            "{msg}"
        );
        drop(first);
        assert!(!path.exists());
        let again = LockFile::acquire(&path).unwrap();
        drop(again);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn stale_and_unreadable_locks() {
        let d = dir("stale");
        let p = d.join("t.lock");
        std::fs::write(&p, "garbage\n").unwrap();
        assert!(
            LockFile::acquire(&p)
                .unwrap_err()
                .to_string()
                .contains("unreadable")
        );
        // Above Linux's largest pid: no such process.
        std::fs::write(&p, "4294967295\nx\n").unwrap();
        if cfg!(target_os = "linux") {
            let l = LockFile::acquire(&p).unwrap();
            assert!(
                std::fs::read_to_string(&p)
                    .unwrap()
                    .starts_with(&std::process::id().to_string())
            );
            // A lock taken over by someone else is left in place.
            std::fs::write(&p, "1\nother\n").unwrap();
            drop(l);
            assert!(p.exists());
        } else {
            assert!(LockFile::acquire(&p).is_err());
        }
        assert!(LockFile::acquire(&d.join("missing/t.lock")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
