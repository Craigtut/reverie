//! Keep the dialer and its allocator in another process. Count only trace
//! metadata. Never record event fields (including peer keys and addresses).
use std::{
    collections::HashSet,
    io::{Read, Write},
    net::Ipv4Addr,
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, endpoint::ConnectionError};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tracing::{Event, Metadata, Subscriber, span};

use crate::driver::{self, ALPN};

const KEYS: usize = 256;
const DENIED: u32 = 13;
static INSERTIONS: AtomicUsize = AtomicUsize::new(0);

struct Counter;

impl Subscriber for Counter {
    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        // Only one event in this module in 1.7.0, emitted after both inserts.
        meta.is_event()
            && meta.target() == "iroh::socket::mapped_addrs"
            && meta.fields().field("key").is_some()
            && meta.fields().field("addr").is_some()
    }
    fn event(&self, _: &Event<'_>) {
        INSERTIONS.fetch_add(1, Relaxed);
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        unreachable!()
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

fn rss_kib() -> Result<u64> {
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()?;
    ensure!(output.status.success());
    Ok(std::str::from_utf8(&output.stdout)?.trim().parse()?)
}

async fn sample(label: &str, ep: &Endpoint, ids: &HashSet<EndpointId>) -> Result<usize> {
    let mut reachable = 0;
    for id in ids {
        reachable += usize::from(ep.remote_info(*id).await.is_some());
    }
    println!(
        "{label}: remote_info={reachable} inserts={} rss_kib={}",
        INSERTIONS.load(Relaxed),
        rss_kib()?
    );
    Ok(reachable)
}

pub async fn clients() -> Result<()> {
    // The only target is a loopback socket. Its disposable public ID and
    // port arrive over a pipe, never through process arguments or logs.
    let mut input = [0; 34];
    std::io::stdin().read_exact(&mut input)?;
    let id = EndpointId::from_bytes(input[..32].try_into()?)?;
    let port = u16::from_be_bytes(input[32..].try_into()?);
    let target = EndpointAddr::new(id).with_ip_addr((Ipv4Addr::LOCALHOST, port).into());
    let first = SecretKey::generate();
    for i in 0..=KEYS {
        let key = if i == 0 || i == KEYS {
            first.clone()
        } else {
            SecretKey::generate()
        };
        let ep = driver::bind(key, 0).await?;
        let conn = ep.connect(target.clone(), ALPN).await?;
        driver::check(&conn)?;
        ensure!(
            matches!(conn.closed().await, ConnectionError::ApplicationClosed(reason)
            if reason.error_code == DENIED.into())
        );
        drop(conn);
        ep.close().await;
        if i == KEYS - 1 {
            // Repeat the first key after idle expiry.
            sleep(Duration::from_secs(68)).await;
        }
    }
    // Wait for the replacement to bind. Only a synthetic, pinned peer
    // reconnects to the same address. There is no pairing or grant here.
    std::io::stdin().read_exact(&mut [0])?;
    let peer = driver::bind(first, 0).await?;
    let conn = peer.connect(target, ALPN).await?;
    driver::check(&conn)?;
    let (_, mut rx) = conn.accept_bi().await?;
    ensure!(rx.read_to_end(2).await? == b"ok");
    conn.close(0u32.into(), b"");
    peer.close().await;
    Ok(())
}

async fn deny(ep: &Endpoint) -> Result<EndpointId> {
    let conn = timeout(Duration::from_secs(10), async {
        let incoming = ep.accept().await.context("closed")?;
        anyhow::Ok(incoming.await?)
    })
    .await??;
    driver::check(&conn)?;
    let id = conn.remote_id();
    conn.close(DENIED.into(), b"");
    Ok(id)
}

pub async fn measure() -> Result<()> {
    ensure!(cfg!(target_os = "macos"), "RSS sampler requires macOS ps");
    tracing::subscriber::set_global_default(Counter)?;
    let mut ids = HashSet::with_capacity(KEYS);
    let key = SecretKey::generate();
    let server = driver::bind(key.clone(), 0).await?;
    let addr = driver::socket(&server);
    sample("bound", &server, &ids).await?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg("clients")
        .stdin(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdin.take().context("no pipe")?;
    pipe.write_all(server.id().as_bytes())?;
    pipe.write_all(&addr.port().to_be_bytes())?;
    let start = Instant::now();
    let result = async {
        let mut first = None;
        for i in 1..=KEYS {
            let id = deny(&server).await?;
            first.get_or_insert(id);
            ensure!(ids.insert(id));
            if matches!(i, 1 | 64 | 128 | KEYS) {
                sample(
                    &format!("refused={i} t={:.2}s", start.elapsed().as_secs_f64()),
                    &server,
                    &ids,
                )
                .await?;
            }
        }
        let idle = Instant::now();
        for seconds in [5, 55, 65] {
            sleep_until(idle + Duration::from_secs(seconds)).await;
            let n = sample(&format!("idle={seconds}s"), &server, &ids).await?;
            if seconds == 65 {
                ensure!(n == 0);
            }
        }
        ensure!(Some(deny(&server).await?) == first);
        let count = sample("repeat", &server, &ids).await?;
        ensure!(count == 1 && INSERTIONS.load(Relaxed) == KEYS);
        server.close().await;
        sample("closed", &server, &ids).await?;
        drop(server);
        sleep(Duration::from_secs(1)).await;
        println!("dropped +1s: rss_kib={}", rss_kib()?);
        let replacement = driver::bind(key, addr.port()).await?;
        ensure!(driver::socket(&replacement) == addr);
        pipe.write_all(b"1")?;
        let conn = replacement.accept().await.context("closed")?.await?;
        driver::check(&conn)?;
        ensure!(Some(conn.remote_id()) == first);
        let (mut tx, _) = conn.open_bi().await?;
        tx.write_all(b"ok").await?;
        tx.finish()?;
        ensure!(matches!(
            conn.closed().await,
            ConnectionError::ApplicationClosed(_)
        ));
        ensure!(INSERTIONS.load(Relaxed) == KEYS + 1);
        println!("replacement: known peer reconnected, one new mapping");
        replacement.close().await;
        anyhow::Ok(())
    }
    .await;
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "client process failed");
    Ok(())
}
