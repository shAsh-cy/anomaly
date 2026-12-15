//! A throwaway local PostgreSQL cluster driven by `initdb` and `pg_ctl`,
//! for tests and for local fault runs (immediate shutdown and restart).
//!
//! Other local users must not reach it: TCP connections authenticate with
//! SCRAM against a generated password kept in a 0600 file beside the data
//! directory, the Unix socket uses peer authentication and mode 0700.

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
    pwfile: PathBuf,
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
    /// server log is `data` with the extension `log`, the superuser
    /// password `data` with the extension `password`.
    pub fn new(bin: &Path, data: &Path, sock: &Path, port: u16) -> Self {
        PgCluster {
            bin: bin.to_path_buf(),
            data: data.to_path_buf(),
            sock: sock.to_path_buf(),
            log: data.with_extension("log"),
            pwfile: data.with_extension("password"),
            port,
        }
    }

    /// TCP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Connection URL for `application_name` `app` on port `port` (the
    /// cluster's own port, or a fault proxy in front of it). It carries the
    /// generated password once `ensure_running` has created it.
    pub fn url_via(&self, port: u16, app: &str) -> String {
        let user = match self.password() {
            Ok(pw) => format!("{LOCAL_DB}:{pw}"),
            Err(_) => LOCAL_DB.to_string(),
        };
        format!("postgres://{user}@127.0.0.1:{port}/{LOCAL_DB}?application_name={app}")
    }

    /// The superuser password, from its file.
    pub fn password(&self) -> Result<String, TargetError> {
        std::fs::read_to_string(&self.pwfile)
            .map(|s| s.trim().to_string())
            .map_err(|e| err("password file", &e.to_string()))
    }

    /// Path of the password file, for `PGPASSFILE`-less tools that take
    /// `PGPASSWORD` from the caller.
    pub fn password_file(&self) -> &Path {
        &self.pwfile
    }

    /// Connection URL to the cluster itself.
    pub fn url(&self, app: &str) -> String {
        self.url_via(self.port, app)
    }

    async fn tool(&self, name: &str, args: &[&str]) -> Result<std::process::Output, TargetError> {
        let mut cmd = Command::new(self.bin.join(name));
        if let Ok(pw) = self.password() {
            cmd.env("PGPASSWORD", pw);
        }
        cmd.args(args)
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
        ensure_password_file(&self.pwfile)?;
        if !self.data.join("PG_VERSION").exists() {
            std::fs::create_dir_all(&self.data).map_err(|e| err("mkdir", &e.to_string()))?;
            let (d, pw) = (self.data_str(), self.pwfile.display().to_string());
            self.tool_ok(
                "initdb",
                &[
                    "-D",
                    &d,
                    "-U",
                    LOCAL_DB,
                    "--auth-local=peer",
                    "--auth-host=scram-sha-256",
                    "--pwfile",
                    &pw,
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
        self.check_own_port()?;
        self.upgrade_trust().await?;
        self.create_db().await
    }

    /// A cluster made before authentication was required still trusts
    /// every local connection: set the password, replace `pg_hba.conf`
    /// and reload.
    async fn upgrade_trust(&self) -> Result<(), TargetError> {
        let hba = self.data.join("pg_hba.conf");
        let text = std::fs::read_to_string(&hba).map_err(|e| err("pg_hba.conf", &e.to_string()))?;
        if !trusts_anyone(&text) {
            return Ok(());
        }
        // Over the driver, not psql: a command line is visible to every
        // local user. The password is hex, so quoting it is safe.
        let pw = self.password()?;
        let mut cfg = tokio_postgres::Config::new();
        cfg.host("127.0.0.1")
            .port(self.port)
            .user(LOCAL_DB)
            .dbname("postgres");
        let (client, conn) = cfg
            .connect(tokio_postgres::NoTls)
            .await
            .map_err(|e| err("connect", &super::session::describe(&e)))?;
        tokio::spawn(async move { drop(conn.await) });
        client
            .batch_execute(&format!("ALTER ROLE {LOCAL_DB} PASSWORD '{pw}'"))
            .await
            .map_err(|e| err("set password", &super::session::describe(&e)))?;
        drop(client);
        std::fs::write(&hba, HBA).map_err(|e| err("pg_hba.conf", &e.to_string()))?;
        let d = self.data_str();
        self.tool_ok("pg_ctl", &["reload", "-D", &d]).await
    }

    /// The postmaster of this data directory listens on `port`: connecting
    /// to the port reaches this cluster and no other (ADR 0014).
    fn check_own_port(&self) -> Result<(), TargetError> {
        let pid = std::fs::read_to_string(self.data.join("postmaster.pid"))
            .map_err(|e| err("postmaster.pid", &e.to_string()))?;
        let port = pid.lines().nth(3).map(str::trim);
        if port == Some(self.port.to_string().as_str()) {
            Ok(())
        } else {
            Err(err(
                "cluster",
                &format!(
                    "{} runs on port {}, not {}",
                    self.data.display(),
                    port.unwrap_or("?"),
                    self.port
                ),
            ))
        }
    }

    /// Start the postmaster and wait until it accepts connections.
    pub async fn start(&self) -> Result<(), TargetError> {
        std::fs::create_dir_all(&self.sock).map_err(|e| err("mkdir", &e.to_string()))?;
        restrict(&self.sock, 0o700)?;
        // fsync is off: faults kill processes, never the machine, so the
        // page cache keeps committed data across an immediate shutdown.
        let opts = format!(
            "-p {} -k {} -c listen_addresses=127.0.0.1 -c unix_socket_permissions=0700 \
             -c fsync=off -c max_connections=200",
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

/// `pg_hba.conf` written over a cluster that trusted local connections.
const HBA: &str = "\
# Written by anomaly: peer on the socket, SCRAM over loopback TCP.
local all all peer
host all all 127.0.0.1/32 scram-sha-256
host all all ::1/128 scram-sha-256
local replication all peer
host replication all 127.0.0.1/32 scram-sha-256
host replication all ::1/128 scram-sha-256
";

/// Whether any active `pg_hba.conf` line uses `trust`.
fn trusts_anyone(hba: &str) -> bool {
    hba.lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .any(|l| l.split_whitespace().any(|w| w == "trust"))
}

/// Set Unix permission bits on `path` (no-op elsewhere).
fn restrict(path: &Path, mode: u32) -> Result<(), TargetError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|e| err("chmod", &e.to_string()))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// Create the password file with a fresh random password if it is
/// missing, and keep it readable by the owner only.
fn ensure_password_file(path: &Path) -> Result<(), TargetError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| err("mkdir", &e.to_string()))?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(path) {
        Ok(mut f) => {
            use std::io::Write as _;
            f.write_all(random_hex(32)?.as_bytes())
                .map_err(|e| err("password file", &e.to_string()))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(err("password file", &e.to_string())),
    }
    restrict(path, 0o600)
}

/// `n` random bytes from the operating system, hex encoded.
fn random_hex(n: usize) -> Result<String, TargetError> {
    use std::io::Read as _;
    let mut buf = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .map_err(|e| err("random", &e.to_string()))?;
    Ok(buf.iter().fold(String::with_capacity(2 * n), |mut s, b| {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
        s
    }))
}

/// An exclusive lock held as a directory, removed on drop. A lock older
/// than two minutes is taken over (its holder died).
pub(crate) struct DirLock(PathBuf);

impl DirLock {
    pub(crate) async fn acquire(path: PathBuf) -> Result<Self, TargetError> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_detection() {
        assert!(trusts_anyone("local all all trust\n"));
        assert!(trusts_anyone(
            "# c\nhost all all 127.0.0.1/32   trust # x\n"
        ));
        assert!(!trusts_anyone(
            "# trust in comments only\nlocal all all peer\n"
        ));
        assert!(!trusts_anyone(HBA));
    }

    #[test]
    fn password_file_is_private_and_stable() {
        let dir = std::env::temp_dir().join(format!("anomaly-pw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = PgCluster::new(Path::new("/bin"), &dir.join("d"), &dir.join("s"), 1);
        assert!(c.password().is_err());
        assert_eq!(
            c.url("a"),
            "postgres://anomaly@127.0.0.1:1/anomaly?application_name=a"
        );
        ensure_password_file(c.password_file()).unwrap();
        let pw = c.password().unwrap();
        assert_eq!(pw.len(), 64);
        ensure_password_file(c.password_file()).unwrap();
        assert_eq!(c.password().unwrap(), pw);
        assert!(
            c.url("a")
                .starts_with(&format!("postgres://anomaly:{pw}@127.0.0.1:1/"))
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(c.password_file())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
