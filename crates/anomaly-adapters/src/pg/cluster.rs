//! A throwaway local PostgreSQL cluster driven by `initdb` and `pg_ctl`,
//! for tests and for local fault runs (immediate shutdown and restart).

use anomaly_target::TargetError;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::process::Command;

/// A local cluster: data directory, socket directory and TCP port.
#[derive(Debug, Clone)]
pub struct PgCluster {
    bin: PathBuf,
    data: PathBuf,
    sock: PathBuf,
    log: PathBuf,
    port: u16,
}

/// Database and role created in every cluster.
pub const LOCAL_DB: &str = "anomaly";

fn err(what: &str, detail: &str) -> TargetError {
    TargetError::Connection(format!("{what}: {}", detail.trim()))
}

impl PgCluster {
    /// A cluster with its data in `data` and its Unix socket in `sock`
    /// (keep that path short: socket paths are limited to 107 bytes),
    /// using the binaries in `bin` and listening on `127.0.0.1:port`. The
    /// server log is `data` with the extension `log`.
    pub fn new(bin: &Path, data: &Path, sock: &Path, port: u16) -> Self {
        PgCluster {
            bin: bin.to_path_buf(),
            data: data.to_path_buf(),
            sock: sock.to_path_buf(),
            log: data.with_extension("log"),
            port,
        }
    }

    /// TCP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Connection URL for `application_name` `app` on port `port` (the
    /// cluster's own port, or a fault proxy in front of it).
    pub fn url_via(&self, port: u16, app: &str) -> String {
        format!("postgres://{LOCAL_DB}@127.0.0.1:{port}/{LOCAL_DB}?application_name={app}")
    }

    /// Connection URL to the cluster itself.
    pub fn url(&self, app: &str) -> String {
        self.url_via(self.port, app)
    }

    async fn tool(&self, name: &str, args: &[&str]) -> Result<std::process::Output, TargetError> {
        Command::new(self.bin.join(name))
            .args(args)
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| err(name, &e.to_string()))
    }

    async fn tool_ok(&self, name: &str, args: &[&str]) -> Result<(), TargetError> {
        let out = self.tool(name, args).await?;
        if out.status.success() {
            Ok(())
        } else {
            Err(err(name, &String::from_utf8_lossy(&out.stderr)))
        }
    }

    fn data_str(&self) -> String {
        self.data.display().to_string()
    }

    /// Whether the postmaster is running.
    pub async fn is_running(&self) -> bool {
        let d = self.data_str();
        self.tool("pg_ctl", &["status", "-D", &d])
            .await
            .is_ok_and(|o| o.status.success())
    }

    /// Create the cluster if needed, start it if stopped, and create the
    /// database. Serialised across processes by a lock file.
    pub async fn ensure_running(&self) -> Result<(), TargetError> {
        let _lock = DirLock::acquire(self.data.with_extension("lock")).await?;
        if !self.data.join("PG_VERSION").exists() {
            std::fs::create_dir_all(&self.data).map_err(|e| err("mkdir", &e.to_string()))?;
            let d = self.data_str();
            self.tool_ok(
                "initdb",
                &[
                    "-D",
                    &d,
                    "-U",
                    LOCAL_DB,
                    "-A",
                    "trust",
                    "-E",
                    "UTF8",
                    "--no-instructions",
                ],
            )
            .await?;
        }
        if !self.is_running().await {
            self.start().await?;
        }
        self.create_db().await
    }

    /// Start the postmaster and wait until it accepts connections.
    pub async fn start(&self) -> Result<(), TargetError> {
        std::fs::create_dir_all(&self.sock).map_err(|e| err("mkdir", &e.to_string()))?;
        // fsync is off: faults kill processes, never the machine, so the
        // page cache keeps committed data across an immediate shutdown.
        let opts = format!(
            "-p {} -k {} -c listen_addresses=127.0.0.1 -c fsync=off -c max_connections=200",
            self.port,
            self.sock.display()
        );
        let (d, l) = (self.data_str(), self.log.display().to_string());
        self.tool_ok(
            "pg_ctl",
            &["start", "-w", "-t", "60", "-D", &d, "-l", &l, "-o", &opts],
        )
        .await
    }

    /// Stop with `-m immediate` (no shutdown checkpoint, like a crash).
    pub async fn stop_immediate(&self) -> Result<(), TargetError> {
        let d = self.data_str();
        self.tool_ok("pg_ctl", &["stop", "-w", "-m", "immediate", "-D", &d])
            .await
    }

    /// Stop cleanly.
    pub async fn stop(&self) -> Result<(), TargetError> {
        let d = self.data_str();
        self.tool_ok("pg_ctl", &["stop", "-w", "-m", "fast", "-D", &d])
            .await
    }

    /// Immediate shutdown followed by a restart (crash recovery runs).
    pub async fn restart_immediate(&self) -> Result<(), TargetError> {
        self.stop_immediate().await?;
        self.start().await
    }

    async fn create_db(&self) -> Result<(), TargetError> {
        let port = self.port.to_string();
        let sql = format!("SELECT 1 FROM pg_database WHERE datname = '{LOCAL_DB}'");
        let out = self
            .tool(
                "psql",
                &[
                    "-h",
                    "127.0.0.1",
                    "-p",
                    &port,
                    "-U",
                    LOCAL_DB,
                    "-d",
                    "postgres",
                    "-tAc",
                    &sql,
                ],
            )
            .await?;
        if String::from_utf8_lossy(&out.stdout).trim() == "1" {
            return Ok(());
        }
        let create = self
            .tool(
                "createdb",
                &["-h", "127.0.0.1", "-p", &port, "-U", LOCAL_DB, LOCAL_DB],
            )
            .await?;
        // A concurrent creator may have won the race; that is fine.
        let stderr = String::from_utf8_lossy(&create.stderr);
        if create.status.success() || stderr.contains("already exists") {
            Ok(())
        } else {
            Err(err("createdb", &stderr))
        }
    }
}

/// An exclusive lock held as a directory, removed on drop. A lock older
/// than two minutes is taken over (its holder died).
struct DirLock(PathBuf);

impl DirLock {
    async fn acquire(path: PathBuf) -> Result<Self, TargetError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| err("mkdir", &e.to_string()))?;
        }
        for _ in 0..1200 {
            if std::fs::create_dir(&path).is_ok() {
                return Ok(DirLock(path));
            }
            let stale = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .is_some_and(|age| age > Duration::from_secs(120));
            if stale {
                let _ = std::fs::remove_dir(&path);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(err("lock", "timed out waiting for the cluster lock"))
    }
}

impl Drop for DirLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}
