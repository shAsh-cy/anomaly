//! TCP fault proxy for local runs. It forwards connections from a
//! localhost port to an upstream address and can, at run time, delay
//! forwarded data, stop forwarding (drop), or reset connections, for one
//! connection or all of them. Random choices come from a seeded generator,
//! so a fault schedule is reproducible for a seed.
#![forbid(unsafe_code)]

mod rng;

use rng::SplitMix64;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// Proxy errors.
#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    /// The listen address is not a loopback address.
    #[error("the fault proxy only listens on loopback addresses")]
    NotLoopback,
    /// Socket error.
    #[error("proxy I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Forwarding behaviour.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mode {
    /// Delay before each forwarded chunk.
    pub delay: Duration,
    /// Extra random delay, uniform in `0..=jitter`, drawn from the seed.
    pub jitter: Duration,
    /// Stop forwarding (data is held until the drop is lifted).
    pub drop: bool,
}

impl Mode {
    fn merge(self, other: Mode) -> Mode {
        Mode {
            delay: self.delay.max(other.delay),
            jitter: self.jitter.max(other.jitter),
            drop: self.drop || other.drop,
        }
    }
}

struct Conn {
    mode: watch::Sender<Mode>,
    kill: watch::Sender<bool>,
}

struct Shared {
    upstream: SocketAddr,
    global: watch::Sender<Mode>,
    conns: Mutex<BTreeMap<u64, Conn>>,
    next_id: Mutex<u64>,
    rng: Mutex<SplitMix64>,
}

/// A running proxy. Dropping it stops accepting and closes connections.
pub struct FaultProxy {
    addr: SocketAddr,
    shared: Arc<Shared>,
    accept: JoinHandle<()>,
}

impl Drop for FaultProxy {
    fn drop(&mut self) {
        self.accept.abort();
        self.reset_all();
    }
}

impl FaultProxy {
    /// Listen on `listen` (loopback only; port 0 picks a free port) and
    /// forward to `upstream`.
    pub async fn start(
        listen: SocketAddr,
        upstream: SocketAddr,
        seed: u64,
    ) -> Result<Self, ProxyError> {
        if !listen.ip().is_loopback() {
            return Err(ProxyError::NotLoopback);
        }
        let listener = TcpListener::bind(listen).await?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            upstream,
            global: watch::Sender::new(Mode::default()),
            conns: Mutex::new(BTreeMap::new()),
            next_id: Mutex::new(0),
            rng: Mutex::new(SplitMix64::new(seed)),
        });
        let s = Arc::clone(&shared);
        let accept = tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let s = Arc::clone(&s);
                tokio::spawn(async move { s.serve(client).await });
            }
        });
        Ok(FaultProxy {
            addr,
            shared,
            accept,
        })
    }

    /// Address clients connect to.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Set the mode for every connection, current and future.
    pub fn set_global(&self, mode: Mode) {
        self.shared.global.send_replace(mode);
    }

    /// Set the mode of one connection. Returns false if it is gone.
    pub fn set_conn(&self, id: u64, mode: Mode) -> bool {
        self.shared
            .with_conns(|m| m.get(&id).map(|c| c.mode.send_replace(mode)))
            .is_some()
    }

    /// Ids of open connections, ascending.
    pub fn connections(&self) -> Vec<u64> {
        self.shared.with_conns(|m| m.keys().copied().collect())
    }

    /// Reset one connection (both sides closed with RST).
    pub fn reset(&self, id: u64) -> bool {
        self.shared
            .with_conns(|m| m.remove(&id).map(|c| c.kill.send_replace(true)))
            .is_some()
    }

    /// Reset every open connection. Returns how many were reset.
    pub fn reset_all(&self) -> usize {
        let all = self.shared.with_conns(std::mem::take);
        for c in all.values() {
            c.kill.send_replace(true);
        }
        all.len()
    }

    /// Reset one open connection chosen by the seeded generator.
    pub fn reset_random(&self) -> Option<u64> {
        let ids = self.connections();
        if ids.is_empty() {
            return None;
        }
        let n = ids.len() as u64;
        let pick = self.shared.rng.lock().map_or(0, |mut r| r.below(n));
        let id = ids[usize::try_from(pick).unwrap_or(0)];
        self.reset(id).then_some(id)
    }
}

impl Shared {
    fn with_conns<T>(&self, f: impl FnOnce(&mut BTreeMap<u64, Conn>) -> T) -> T {
        match self.conns.lock() {
            Ok(mut g) => f(&mut g),
            Err(p) => f(&mut p.into_inner()),
        }
    }

    fn register(&self) -> (u64, watch::Receiver<Mode>, watch::Receiver<bool>) {
        let id = match self.next_id.lock() {
            Ok(mut n) => {
                *n += 1;
                *n
            }
            Err(_) => 0,
        };
        let (mode, mode_rx) = watch::channel(Mode::default());
        let (kill, kill_rx) = watch::channel(false);
        self.with_conns(|m| m.insert(id, Conn { mode, kill }));
        (id, mode_rx, kill_rx)
    }

    fn jitter(&self, max: Duration) -> Duration {
        if max.is_zero() {
            return Duration::ZERO;
        }
        let nanos = u64::try_from(max.as_nanos()).unwrap_or(u64::MAX);
        let pick = self
            .rng
            .lock()
            .map_or(0, |mut r| r.below(nanos.saturating_add(1)));
        Duration::from_nanos(pick)
    }

    async fn serve(self: Arc<Self>, client: TcpStream) {
        let Ok(upstream) = TcpStream::connect(self.upstream).await else {
            let _ = client.set_zero_linger();
            return;
        };
        let _ = client.set_nodelay(true);
        let _ = upstream.set_nodelay(true);
        let (id, mode, kill) = self.register();
        let (cr, cw) = client.into_split();
        let (ur, uw) = upstream.into_split();
        let a = Pump {
            shared: Arc::clone(&self),
            mode: mode.clone(),
            kill: kill.clone(),
        };
        let b = Pump {
            shared: Arc::clone(&self),
            mode,
            kill,
        };
        let (ra, rb) = tokio::join!(a.run(cr, uw), b.run(ur, cw));
        self.with_conns(|m| m.remove(&id));
        // Reunite the halves to close each socket with RST on reset.
        for (r, w) in [ra, rb] {
            if let Ok(s) = r.reunite(w) {
                let _ = s.set_zero_linger();
            }
        }
    }
}

struct Pump {
    shared: Arc<Shared>,
    mode: watch::Receiver<Mode>,
    kill: watch::Receiver<bool>,
}

type Half = (
    tokio::net::tcp::OwnedReadHalf,
    tokio::net::tcp::OwnedWriteHalf,
);

impl Pump {
    fn current(&self) -> Mode {
        self.shared.global.borrow().merge(*self.mode.borrow())
    }

    /// Wait while forwarding is dropped. Returns false when killed.
    async fn wait_open(&mut self) -> bool {
        let mut global = self.shared.global.subscribe();
        loop {
            if *self.kill.borrow() {
                return false;
            }
            if !self.current().drop {
                return true;
            }
            tokio::select! {
                _ = self.kill.changed() => {}
                _ = self.mode.changed() => {}
                _ = global.changed() => {}
            }
        }
    }

    async fn run(
        mut self,
        mut from: tokio::net::tcp::OwnedReadHalf,
        mut to: tokio::net::tcp::OwnedWriteHalf,
    ) -> Half {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = tokio::select! {
                r = from.read(&mut buf) => match r { Ok(0) | Err(_) => break, Ok(n) => n },
                _ = self.kill.changed() => break,
            };
            if !self.wait_open().await {
                break;
            }
            let m = self.current();
            let pause = m.delay + self.shared.jitter(m.jitter);
            if !pause.is_zero() {
                tokio::select! {
                    () = tokio::time::sleep(pause) => {}
                    _ = self.kill.changed() => break,
                }
            }
            if *self.kill.borrow() || to.write_all(&buf[..n]).await.is_err() {
                break;
            }
        }
        if !*self.kill.borrow() {
            let _ = to.shutdown().await;
        }
        (from, to)
    }
}
