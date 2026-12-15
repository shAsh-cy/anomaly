//! Local test clusters owned by one checkout.
//!
//! Two checkouts of this repository on one machine must never share, stop
//! or connect to each other's cluster. Each cluster lives under
//! `<checkout>/.local-data/pg/<name>`; its port is derived from a hash of
//! the checkout's absolute path into 55000 to 59999 and then probed for a
//! free one. The chosen port and data directory are written to
//! `<checkout>/.local-data/pg/<name>.port`. A running cluster's port is
//! read from its own `postmaster.pid`, so the harness only ever connects
//! to the postmaster of its own data directory. When the socket path
//! would exceed the 107-byte limit (a deep worktree or temporary clone),
//! the socket moves to a short directory in the temporary directory named
//! by a hash of the data directory (`socket_dir`).

use super::PgCluster;
use super::cluster::DirLock;
use anomaly_target::TargetError;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};

/// First port of the range clusters are allocated from.
pub const PORT_BASE: u16 = 55_000;
/// Number of ports in the range (55000 to 59999).
pub const PORT_SPAN: u16 = 5_000;

fn err(what: &str, detail: impl std::fmt::Display) -> TargetError {
    TargetError::Connection(format!("{what}: {detail}"))
}

/// The port a checkout starts probing from for cluster `name`: FNV-1a of
/// the canonical checkout path and the name, into the range.
pub fn base_port(checkout: &Path, name: &str) -> u16 {
    let h = fnv(checkout, name.as_bytes());
    // The remainder is below PORT_SPAN, so it fits a u16.
    PORT_BASE + u16::try_from(h % u64::from(PORT_SPAN)).unwrap_or(0)
}

/// FNV-1a of a path's bytes, a zero byte and `extra`.
fn fnv(path: &Path, extra: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let bytes = path.as_os_str().as_encoded_bytes();
    for b in bytes.iter().chain(&[0u8]).chain(extra) {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Longest Unix socket path PostgreSQL accepts (`sun_path` less the NUL).
const SOCKET_MAX: usize = 107;
/// Room for `/.s.PGSQL.NNNNN` (15 bytes), appended by the server, plus one.
const SOCKET_FILE: usize = 16;

/// The socket directory to use for `sock`: `sock` itself when the socket
/// path fits, else a short directory in the system temporary directory
/// named by a hash of the data directory, so a deep checkout (a worktree,
/// a temporary clone) can still start its cluster. The data directory,
/// port and lock file stay in the checkout.
pub fn socket_dir(sock: &Path, data: &Path) -> PathBuf {
    if sock.as_os_str().len() + SOCKET_FILE <= SOCKET_MAX {
        return sock.to_path_buf();
    }
    std::env::temp_dir().join(format!("anomaly-pg-{:016x}", fnv(data, b"sock")))
}

/// Whether nothing listens on `127.0.0.1:port` (a bind succeeds).
pub fn port_free(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
}

/// The first free port at or after `base_port`, wrapping inside the range,
/// skipping `taken`.
fn probe(checkout: &Path, name: &str, taken: &[u16]) -> Result<u16, TargetError> {
    let start = base_port(checkout, name) - PORT_BASE;
    (0..PORT_SPAN)
        .map(|i| PORT_BASE + (start + i) % PORT_SPAN)
        .find(|p| !taken.contains(p) && port_free(*p))
        .ok_or_else(|| err("port", "no free port in 55000 to 59999"))
}

/// The port in `postmaster.pid` when that postmaster is alive.
fn running_port(data: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(data.join("postmaster.pid")).ok()?;
    let mut lines = text.lines();
    let pid: u32 = lines.next()?.trim().parse().ok()?;
    let port = lines.nth(2)?.trim().parse().ok()?;
    Path::new(&format!("/proc/{pid}")).exists().then_some(port)
}

/// `path` made absolute and normalised: the existing prefix is
/// canonicalised, the rest appended.
fn absolute(path: &Path) -> Result<PathBuf, TargetError> {
    let mut existing = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| err("current directory", e))?
            .join(path)
    };
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(std::ffi::OsStr::to_os_string) else {
            break;
        };
        tail.push(name);
        existing.pop();
    }
    let mut out = existing
        .canonicalize()
        .map_err(|e| err("path", format!("{}: {e}", existing.display())))?;
    for name in tail.into_iter().rev() {
        if name == ".." || name == "." {
            return Err(err("path", format!("{} is not normalised", path.display())));
        }
        out.push(name);
    }
    Ok(out)
}

/// A cluster of this checkout with an allocated port.
#[derive(Debug, Clone)]
pub struct LocalCluster {
    /// The cluster.
    pub cluster: PgCluster,
    /// Canonical checkout root.
    pub checkout: PathBuf,
}

/// Open cluster `name` of the checkout at `checkout`, with its data in
/// `data` and its socket in `sock` (both must lie inside the checkout),
/// allocating a port: the running postmaster's own port; else the port
/// recorded in the lock file when it is still free; else the first free
/// port from the checkout's hash. Allocation is serialised per cluster.
pub async fn open(
    bin: &Path,
    checkout: &Path,
    name: &str,
    data: &Path,
    sock: &Path,
) -> Result<LocalCluster, TargetError> {
    let checkout = absolute(checkout)?;
    let (data, sock) = (absolute(data)?, absolute(sock)?);
    for (what, p) in [("data directory", &data), ("socket directory", &sock)] {
        if !p.starts_with(&checkout) || p == &checkout {
            return Err(err(
                "cluster",
                format!(
                    "{what} {} is outside this checkout ({}); the harness only uses its own clusters",
                    p.display(),
                    checkout.display()
                ),
            ));
        }
    }
    let lockfile = data.with_extension("port");
    let _lock = DirLock::acquire(data.with_extension("alloc")).await?;
    let port = match running_port(&data) {
        Some(p) => p,
        None => match recorded(&lockfile, &data) {
            Some(p) if port_free(p) => p,
            _ => probe(&checkout, name, &[])?,
        },
    };
    write_lockfile(&lockfile, port, &data)?;
    Ok(LocalCluster {
        cluster: PgCluster::new(bin, &data, &socket_dir(&sock, &data), port),
        checkout,
    })
}

/// The cluster `name` at its default place:
/// `<checkout>/.local-data/pg/<name>`, socket `<name>.s` beside it.
pub async fn open_default(
    bin: &Path,
    checkout: &Path,
    name: &str,
) -> Result<LocalCluster, TargetError> {
    let pg = checkout.join(".local-data/pg");
    open(
        bin,
        checkout,
        name,
        &pg.join(name),
        &pg.join(format!("{name}.s")),
    )
    .await
}

fn recorded(lockfile: &Path, data: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(lockfile).ok()?;
    let mut port = None;
    let mut same = false;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("port ") {
            port = p.trim().parse().ok();
        } else if let Some(d) = line.strip_prefix("data ") {
            same = Path::new(d.trim()) == data;
        }
    }
    port.filter(|_| same)
}

fn write_lockfile(lockfile: &Path, port: u16, data: &Path) -> Result<(), TargetError> {
    if let Some(dir) = lockfile.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err("mkdir", e))?;
    }
    let tmp = lockfile.with_extension("port.tmp");
    std::fs::write(&tmp, format!("port {port}\ndata {}\n", data.display()))
        .and_then(|()| std::fs::rename(&tmp, lockfile))
        .map_err(|e| err("lock file", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_socket_paths_move_to_a_short_directory() {
        let short = Path::new("/r/.local-data/pg/main.s");
        assert_eq!(
            socket_dir(short, Path::new("/r/.local-data/pg/main")),
            short
        );
        let deep = PathBuf::from(format!("/{}/.local-data/pg/main.s", "d".repeat(100)));
        let data = deep.with_extension("");
        let s = socket_dir(&deep, &data);
        assert!(s.starts_with(std::env::temp_dir()), "{}", s.display());
        assert!(s.as_os_str().len() + SOCKET_FILE <= SOCKET_MAX);
        assert_eq!(s, socket_dir(&deep, &data));
        assert_ne!(s, socket_dir(&deep, &data.with_file_name("fault")));
    }

    #[test]
    fn base_port_is_in_range_and_depends_on_path_and_name() {
        let a = base_port(Path::new("/home/u/a"), "main");
        let b = base_port(Path::new("/home/u/b"), "main");
        let f = base_port(Path::new("/home/u/a"), "fault");
        for p in [a, b, f] {
            assert!((PORT_BASE..PORT_BASE + PORT_SPAN).contains(&p));
        }
        assert_ne!(a, b);
        assert_ne!(a, f);
        assert_eq!(a, base_port(Path::new("/home/u/a"), "main"));
    }

    #[test]
    fn probe_skips_busy_ports() {
        let dir = Path::new("/nonexistent/checkout");
        let first = probe(dir, "x", &[]).unwrap();
        let _hold = TcpListener::bind((Ipv4Addr::LOCALHOST, first));
        let next = probe(dir, "x", &[]).unwrap();
        assert_ne!(first, next);
        let skip = probe(dir, "x", &[next]).unwrap();
        assert_ne!(skip, next);
    }

    #[test]
    fn lockfile_round_trip_requires_the_same_data_directory() {
        let dir = std::env::temp_dir().join(format!("anomaly-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lf = dir.join("main.port");
        write_lockfile(&lf, 55_123, &dir.join("main")).unwrap();
        assert_eq!(recorded(&lf, &dir.join("main")), Some(55_123));
        assert_eq!(recorded(&lf, &dir.join("other")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn refuses_a_data_directory_outside_the_checkout() {
        let root = std::env::temp_dir().join(format!("anomaly-co-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let outside = std::env::temp_dir().join("anomaly-elsewhere/pg");
        let e = open(Path::new("/bin"), &root, "main", &outside, &root.join("s"))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("outside this checkout"), "{e}");
        let e = open(
            Path::new("/bin"),
            &root,
            "main",
            &root.join("../x/pg"),
            &root.join("s"),
        )
        .await
        .unwrap_err();
        assert!(e.to_string().contains("outside") || e.to_string().contains("normalised"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn running_port_reads_a_live_postmaster_pid() {
        let dir = std::env::temp_dir().join(format!("anomaly-pmpid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let me = std::process::id();
        std::fs::write(dir.join("postmaster.pid"), format!("{me}\n/d\n1\n55001\n")).unwrap();
        assert_eq!(running_port(&dir), Some(55_001));
        std::fs::write(dir.join("postmaster.pid"), "999999999\n/d\n1\n55001\n").unwrap();
        assert_eq!(running_port(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
