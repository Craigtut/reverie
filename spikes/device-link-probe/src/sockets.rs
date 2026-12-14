use std::{
    collections::BTreeMap,
    io::ErrorKind,
    net::{IpAddr, SocketAddr, UdpSocket},
    process::Command,
    time::Duration,
};

use anyhow::{Result, ensure};
use iroh::{Endpoint, SecretKey, endpoint::BindError};
use tokio::time::{Instant, sleep, timeout};

use crate::driver::{self, dual};

const PORTS: [u16; 2] = [54681, 54682];

fn released(addr: SocketAddr) -> Result<bool> {
    match UdpSocket::bind(addr) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::AddrInUse => Ok(false),
        Err(error) => Err(error.into()),
    }
}

async fn exchange(peer: &Endpoint, host: &Endpoint) -> Result<()> {
    let (dialed, accepted) = driver::connect(peer, host).await?;
    let (mut tx, _) = dialed.open_bi().await?;
    tx.write_all(b"live").await?;
    tx.finish()?;
    let (_, mut rx) = accepted.accept_bi().await?;
    ensure!(rx.read_to_end(4).await? == b"live");
    accepted.close(0u32.into(), b"");
    dialed.closed().await;
    Ok(())
}

#[tokio::test]
async fn q6_i14_replace_with_same_key_and_port() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let key = SecretKey::generate();
        let peer_key = SecretKey::generate();
        let peer = driver::bind(peer_key.clone(), 0).await?;
        let host = driver::bind(key.clone(), 0).await?;
        let addr = driver::socket(&host);
        ensure!(!released(addr)?);
        exchange(&peer, &host).await?;
        let held = host.clone();
        host.close().await;
        drop(host);
        let released_with_clone = released(addr)?;
        let start = Instant::now();
        drop(held);
        while !released(addr)? {
            sleep(Duration::from_millis(5)).await;
        }
        println!("Q6 observation released_with_clone={released_with_clone} exclusive_bind_after_drop_us={}", start.elapsed().as_micros());
        let replacement = driver::bind(key.clone(), addr.port()).await?;
        ensure!(replacement.id() == key.public() && driver::socket(&replacement) == addr);
        exchange(&peer, &replacement).await?;

        let moved = driver::bind(peer_key, 0).await?;
        ensure!(moved.id() == peer.id() && driver::socket(&peer) != driver::socket(&moved));
        peer.close().await;
        exchange(&moved, &replacement).await?;
        tokio::join!(moved.close(), replacement.close());
        anyhow::Ok(())
    })
    .await?
}

async fn bind_or_fallback(port: u16) -> Result<(Endpoint, bool)> {
    let key = SecretKey::generate();
    match dual(key.clone(), port).await {
        Ok(ep) => Ok((ep, false)),
        Err(BindError::Sockets { source, .. }) if source.kind() == ErrorKind::AddrInUse => {
            let ep = dual(key.clone(), 0).await?;
            ensure!(ep.id() == key.public());
            Ok((ep, true))
        }
        Err(error) => Err(error.into()),
    }
}

async fn advertised(ep: &Endpoint, case: &str) -> Result<Vec<SocketAddr>> {
    let sockets = ep.bound_sockets();
    ensure!(sockets.len() == 2 && sockets[0].is_ipv4() != sockets[1].is_ipv4());
    ensure!(
        sockets
            .iter()
            .all(|s| s.ip().is_unspecified() && s.port() > 0)
    );
    // Give the network watcher time to populate its interface snapshot.
    sleep(Duration::from_secs(1)).await;
    let addr = ep.addr();
    ensure!(addr.relay_urls().next().is_none());
    let routes: Vec<_> = addr.ip_addrs().copied().collect();
    ensure!(!routes.is_empty());
    for route in &routes {
        ensure!(
            sockets
                .iter()
                .any(|s| s.is_ipv4() == route.is_ipv4() && s.port() == route.port())
        );
    }
    println!(
        "Q9 observation case={case} advertised={} equal_family_ports={}",
        routes.len(),
        sockets[0].port() == sockets[1].port()
    );
    Ok(routes)
}

#[tokio::test]
async fn q9_i8_dual_bind_and_busy_port_fallback() -> Result<()> {
    for (index, port) in PORTS.into_iter().enumerate() {
        let (ep, fallback) = bind_or_fallback(port).await?;
        ensure!(!fallback && ep.bound_sockets().iter().all(|s| s.port() == port));
        advertised(&ep, &format!("fixed_{index}")).await?;
        let (alternate, fallback) = bind_or_fallback(port).await?;
        ensure!(fallback && alternate.bound_sockets().iter().all(|s| s.port() != port));
        advertised(&alternate, &format!("fallback_{index}")).await?;
        tokio::join!(ep.close(), alternate.close());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires macOS with Tailscale up and its CLI on PATH"]
async fn q9_interface_coverage() -> Result<()> {
    let output = Command::new("tailscale").arg("ip").output()?;
    ensure!(output.status.success());
    let tail = std::str::from_utf8(&output.stdout)?
        .lines()
        .map(str::parse::<IpAddr>)
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(tail.iter().any(IpAddr::is_ipv4));
    let ep = dual(SecretKey::generate(), 0).await?;
    let routes = advertised(&ep, "interfaces").await?;
    let os = Command::new("/sbin/ifconfig").output()?;
    ensure!(os.status.success());
    let mut interfaces = Vec::new();
    for row in std::str::from_utf8(&os.stdout)?.lines() {
        let mut words = row.split_whitespace();
        if matches!(words.next(), Some("inet" | "inet6")) {
            let ip = words
                .next()
                .unwrap()
                .split('%')
                .next()
                .unwrap()
                .parse::<IpAddr>()?;
            interfaces.push(ip);
        }
    }
    interfaces.sort();
    interfaces.dedup();
    ensure!(routes.iter().all(|r| interfaces.contains(&r.ip())));
    let counts = interface_counts(&interfaces, &tail, &routes);
    println!(
        "Q9 observation Tailscale CLI v4={} v6={} classes (OS, Iroh)={counts:?}",
        tail.iter().filter(|ip| ip.is_ipv4()).count(),
        tail.iter().filter(|ip| ip.is_ipv6()).count()
    );
    ep.close().await;
    Ok(())
}

fn interface_counts(
    interfaces: &[IpAddr],
    tail: &[IpAddr],
    routes: &[SocketAddr],
) -> BTreeMap<&'static str, (usize, usize)> {
    // Keep absent families visible even if the CLI lists them but the OS doesn't.
    let mut counts = BTreeMap::from([("Tailscale v4", (0, 0)), ("Tailscale v6", (0, 0))]);
    for &ip in interfaces {
        let class = match ip {
            IpAddr::V4(_) if tail.contains(&ip) => "Tailscale v4",
            IpAddr::V6(_) if tail.contains(&ip) => "Tailscale v6",
            _ if ip.is_loopback() => "loopback",
            IpAddr::V4(v) if v.is_private() => "private v4",
            IpAddr::V4(_) => "other v4",
            IpAddr::V6(v) if v.is_unicast_link_local() => "link-local v6",
            IpAddr::V6(v) if v.is_unique_local() => "other ULA",
            IpAddr::V6(_) => "other v6",
        };
        let (known, reported) = counts.entry(class).or_insert((0, 0));
        *known += 1;
        *reported += usize::from(routes.iter().any(|r| r.ip() == ip));
    }
    counts
}

#[test]
fn q9_synthetic_census_distinguishes_absent_and_unadvertised_families() {
    let v4 = IpAddr::from([192, 0, 2, 1]);
    let v6 = IpAddr::from([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1]);
    let expected = [v4, v6];
    let routes = [SocketAddr::new(v4, 1)];
    let partial = interface_counts(&[v4], &expected, &routes);
    assert_eq!(partial["Tailscale v4"], (1, 1));
    assert_eq!(partial["Tailscale v6"], (0, 0));
    let both = interface_counts(&expected, &expected, &routes);
    assert_eq!(both["Tailscale v6"], (1, 0));
}
