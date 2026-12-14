//! Q3 observes the first headers and counts datagrams on a loopback hop.
//! No packet payloads are logged. Q4 keeps distinct Incoming handles alive.
use std::{net::Ipv4Addr, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{ConnectingError, ConnectionError, IncomingAddr, TransportErrorCode},
    protocol::{IncomingFilter, IncomingFilterOutcome as Verdict},
};
use tokio::{net::UdpSocket, time::timeout};

use crate::driver::{self, ALPN};

async fn manual(server: &Endpoint, filter: IncomingFilter, ignored: &mut usize) -> Result<()> {
    loop {
        let incoming = server.accept().await.context("listener closed")?;
        ensure!(
            matches!(incoming.remote_addr(), IncomingAddr::Ip(addr) if addr.ip().is_loopback())
        );
        match filter(&incoming) {
            Verdict::Accept => {
                let conn = incoming.accept()?.await?;
                driver::check(&conn)?;
                conn.closed().await;
                return Ok(());
            }
            Verdict::Retry => {
                if let Err(error) = incoming.retry() {
                    error.into_incoming().refuse();
                }
            }
            Verdict::Reject => incoming.refuse(),
            Verdict::Ignore => {
                incoming.ignore();
                *ignored += 1;
            }
            _ => anyhow::bail!("unknown verdict"),
        }
    }
}

async fn observe(verdict: Verdict) -> Result<()> {
    let client = driver::local().await?;
    let server = driver::local().await?;
    let hop = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let target = EndpointAddr::new(server.id()).with_ip_addr(hop.local_addr()?);
    let dial = client
        .connect_with_opts(target, ALPN, Default::default())
        .await?;
    let filter: IncomingFilter = Arc::new(move |incoming| {
        if verdict == Verdict::Retry && incoming.remote_addr_validated() {
            Verdict::Accept
        } else {
            verdict
        }
    });
    let mut sent = 0;
    let mut replies = 0;
    let mut retries = 0;
    let mut buf = [0; 65535];
    let relay = async {
        loop {
            let (len, src) = hop.recv_from(&mut buf).await?;
            let dst = if src == driver::socket(&server) {
                replies += 1;
                // RFC 9000 section 17.2.5, QUIC v1 long header, type 0b11.
                if len >= 5 && buf[0] & 0xb0 == 0xb0 && buf[1..5] == 1u32.to_be_bytes() {
                    retries += 1;
                }
                driver::socket(&client)
            } else {
                if src != driver::socket(&client) {
                    break Err::<(), _>(anyhow::anyhow!("unexpected sender"));
                }
                sent += 1;
                driver::socket(&server)
            };
            hop.send_to(&buf[..len], dst).await?;
        }
    };
    let mut ignored = 0;
    let exchange = async {
        let listener = manual(&server, filter, &mut ignored);
        tokio::pin!(listener);
        tokio::select! {
            result = &mut listener => {result?; anyhow::bail!("listener ended before dial")}
            result = timeout(Duration::from_millis(1500), dial) => match verdict {
                Verdict::Accept | Verdict::Retry => {
                    let conn = result??;
                    driver::check(&conn)?;
                    conn.close(0u32.into(), b"");
                    listener.await?;
                }
                Verdict::Reject => ensure!(matches!(result?, Err(ConnectingError::ConnectionError {
                    source: ConnectionError::ConnectionClosed(ref e), ..
                }) if e.error_code == TransportErrorCode::CONNECTION_REFUSED)),
                Verdict::Ignore => ensure!(result.is_err()),
                _ => unreachable!(),
            }
        }
        anyhow::Ok(())
    };
    tokio::select! {
        result = exchange => result?,
        result = relay => result?,
    }
    println!(
        "{verdict:?}: dialer={sent} listener={replies} retry_packets={retries} ignored={ignored}"
    );
    ensure!((ignored > 0) == (verdict == Verdict::Ignore));
    ensure!(sent > 0 && (replies == 0) == (verdict == Verdict::Ignore));
    ensure!(retries == usize::from(verdict == Verdict::Retry));
    tokio::join!(client.close(), server.close());
    Ok(())
}

#[tokio::test]
async fn q3_manual_verdicts_on_udp() -> Result<()> {
    for verdict in [
        Verdict::Accept,
        Verdict::Retry,
        Verdict::Reject,
        Verdict::Ignore,
    ] {
        timeout(Duration::from_secs(10), observe(verdict)).await??;
    }
    Ok(())
}

#[tokio::test]
async fn q4_i9_accept_with_limits_do_not_set_listener_limits() -> Result<()> {
    timeout(Duration::from_secs(15), async {
        let server = driver::local().await?;
        let first = driver::local().await?;
        let second = driver::local().await?;
        for reset in [false, true] {
            let per_accept = server
                .create_server_config_builder(vec![ALPN.to_vec()])
                .set_max_incoming(1)
                .set_incoming_buffer_size(1)
                .set_incoming_buffer_size_total(1)
                .build();
            let dial = first
                .connect_with_opts(driver::target(&server), ALPN, Default::default())
                .await?;
            let accepted = server
                .accept()
                .await
                .context("closed")?
                .accept_with(Arc::new(per_accept))?;
            let (a, b) = tokio::try_join!(dial, accepted)?;
            driver::check(&a)?;
            driver::check(&b)?;
            a.close(0u32.into(), b"");
            b.closed().await;
            if reset {
                server.set_alpns(vec![ALPN.to_vec()]);
            }
            let left = first
                .connect_with_opts(driver::target(&server), ALPN, Default::default())
                .await?;
            let one = server.accept().await.context("closed")?;
            let right = second
                .connect_with_opts(driver::target(&server), ALPN, Default::default())
                .await?;
            let two = server.accept().await.context("closed")?;
            ensure!(one.remote_addr() != two.remote_addr());
            one.refuse();
            two.refuse();
            let (x, y) = tokio::join!(left, right);
            ensure!(x.is_err() && y.is_err());
            println!("set_alpns={reset}: held two pending after accept_with(max_incoming=1)");
        }
        tokio::join!(server.close(), first.close(), second.close());
        anyhow::Ok(())
    })
    .await?
}
