//! Fault proxy against a local echo server: pass-through, delay, drop,
//! reset (global, per connection and seeded random), and refusals.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_panics_doc)]

use anomaly_faultproxy::{FaultProxy, Mode, ProxyError};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn echo() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    a
}

async fn proxy(seed: u64) -> FaultProxy {
    FaultProxy::start("127.0.0.1:0".parse().unwrap(), echo().await, seed)
        .await
        .unwrap()
}

async fn ping(s: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    s.write_all(b"ping").await?;
    let mut buf = [0u8; 4];
    s.read_exact(&mut buf).await?;
    Ok(buf.to_vec())
}

async fn wait_conns(p: &FaultProxy, n: usize) {
    for _ in 0..100 {
        if p.connections().len() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("connections not registered");
}

#[tokio::test]
async fn passes_through_and_delays() {
    let p = proxy(1).await;
    let mut c = TcpStream::connect(p.addr()).await.unwrap();
    assert_eq!(ping(&mut c).await.unwrap(), b"ping");
    p.set_global(Mode {
        delay: Duration::from_millis(100),
        ..Mode::default()
    });
    let t = Instant::now();
    assert_eq!(ping(&mut c).await.unwrap(), b"ping");
    assert!(
        t.elapsed() >= Duration::from_millis(200),
        "both directions are delayed"
    );
    p.set_global(Mode::default());
    let id = p.connections()[0];
    assert!(p.set_conn(
        id,
        Mode {
            jitter: Duration::from_millis(20),
            ..Mode::default()
        }
    ));
    assert_eq!(ping(&mut c).await.unwrap(), b"ping");
    assert!(!p.set_conn(999, Mode::default()));
}

#[tokio::test]
async fn drop_holds_data_until_lifted() {
    let p = proxy(2).await;
    let mut c = TcpStream::connect(p.addr()).await.unwrap();
    assert_eq!(ping(&mut c).await.unwrap(), b"ping");
    p.set_global(Mode {
        drop: true,
        ..Mode::default()
    });
    let stalled = tokio::time::timeout(Duration::from_millis(200), ping(&mut c)).await;
    assert!(stalled.is_err(), "data passed while dropped");
    p.set_global(Mode::default());
    let mut buf = [0u8; 4];
    tokio::time::timeout(Duration::from_secs(2), c.read_exact(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&buf, b"ping");
}

#[tokio::test]
async fn resets() {
    let p = proxy(3).await;
    let mut a = TcpStream::connect(p.addr()).await.unwrap();
    let mut b = TcpStream::connect(p.addr()).await.unwrap();
    assert_eq!(ping(&mut a).await.unwrap(), b"ping");
    assert_eq!(ping(&mut b).await.unwrap(), b"ping");
    wait_conns(&p, 2).await;
    let ids = p.connections();
    assert!(p.reset(ids[0]));
    assert!(!p.reset(ids[0]));
    let first_dead = ping(&mut a).await.is_err();
    let second_ok = ping(&mut b).await.is_ok();
    assert!(first_dead && second_ok);
    assert_eq!(p.reset_all(), 1);
    assert!(ping(&mut b).await.is_err());
    assert_eq!(p.reset_random(), None);
}

#[tokio::test]
async fn seeded_choice_is_reproducible() {
    let mut picks = Vec::new();
    for _ in 0..2 {
        let p = proxy(42).await;
        let mut conns = Vec::new();
        for _ in 0..4 {
            let mut c = TcpStream::connect(p.addr()).await.unwrap();
            ping(&mut c).await.unwrap();
            conns.push(c);
        }
        wait_conns(&p, 4).await;
        let base = p.connections()[0];
        let mut seq = Vec::new();
        for _ in 0..3 {
            seq.push(p.reset_random().unwrap() - base);
        }
        picks.push(seq);
    }
    assert_eq!(picks[0], picks[1]);
}

#[tokio::test]
async fn refusals() {
    let r = FaultProxy::start(
        "0.0.0.0:0".parse().unwrap(),
        "127.0.0.1:1".parse().unwrap(),
        0,
    )
    .await;
    assert!(matches!(r, Err(ProxyError::NotLoopback)));
    // Upstream down: the client connection is closed.
    let p = FaultProxy::start(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:9".parse().unwrap(),
        0,
    )
    .await
    .unwrap();
    let mut c = TcpStream::connect(p.addr()).await.unwrap();
    assert!(ping(&mut c).await.is_err());
}
