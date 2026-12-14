use std::time::Duration;

use anyhow::{Context, Result, ensure};
use iroh::{
    Endpoint,
    endpoint::{ConnectingError, ConnectionError, TransportErrorCode, ZeroRttStatus},
};
use rustls::NamedGroup;
use tokio::time::timeout;

use crate::driver::{self, ALPN, peer};

async fn reconnect(tickets: usize) -> Result<()> {
    let client = peer(NamedGroup::X25519MLKEM768, tickets).await?;
    let server = driver::local().await?;
    let (dialed, accepted) = driver::connect(&client, &server).await?;
    // Wait for post-handshake traffic before testing the ticket cache.
    let (mut tx, _) = accepted.open_bi().await?;
    tx.write_all(b"ready").await?;
    tx.finish()?;
    let (_, mut rx) = dialed.accept_bi().await?;
    ensure!(rx.read_to_end(5).await? == b"ready");
    dialed.close(0u32.into(), b"");
    accepted.closed().await;
    let dial = client
        .connect_with_opts(driver::target(&server), ALPN, Default::default())
        .await?;

    // Only the adversarial test dialer requests 0-RTT. The listener doesn't
    // even poll accept until both streams have been written.
    match dial.into_0rtt() {
        Ok(early) => {
            ensure!(tickets > 0);
            for n in [1, 2] {
                let (mut tx, _) = early.open_bi().await?;
                tx.write_all(&[n]).await?;
                tx.finish()?;
            }
            let accepted = server.accept().await.context("closed")?.await?;
            let ZeroRttStatus::Accepted(resumed) = early.handshake_completed().await? else {
                anyhow::bail!("server rejected early data")
            };
            driver::check(&resumed)?;
            driver::check(&accepted)?;
            for n in [1, 2] {
                let (_, mut rx) = accepted.accept_bi().await?;
                ensure!(!rx.is_0rtt());
                ensure!(rx.read_to_end(1).await? == [n]);
            }
            println!(
                "server cache=0, client cache={tickets}: early data accepted, both flags false"
            );
        }
        Err(full) => {
            ensure!(tickets == 0);
            let (out, incoming) = tokio::join!(full, async {
                server
                    .accept()
                    .await
                    .context("closed")?
                    .await
                    .map_err(anyhow::Error::from)
            });
            driver::check(&out?)?;
            driver::check(&incoming?)?;
            println!("server cache=0, client cache=0: no early dial available");
        }
    }
    tokio::join!(client.close(), server.close());
    Ok(())
}

#[tokio::test]
async fn q1_i2_server_cache_zero_still_accepts_early_streams() -> Result<()> {
    for tickets in [8, 0] {
        timeout(Duration::from_secs(10), reconnect(tickets)).await??;
    }
    Ok(())
}

#[tokio::test]
async fn q2_i8_classical_pair_negotiates_x25519() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let client = peer(NamedGroup::X25519, 0).await?;
        let server = peer(NamedGroup::X25519, 0).await?;
        let dial = client
            .connect_with_opts(driver::target(&server), ALPN, Default::default())
            .await?;
        let incoming = server.accept().await.context("closed")?;
        let (out, received) = tokio::try_join!(dial, incoming)?;
        ensure!(out.remote_id() == server.id() && received.remote_id() == client.id());
        for conn in [&out, &received] {
            ensure!(driver::negotiated_group(conn.handshake_data())? == NamedGroup::X25519);
            ensure!(driver::check(conn).is_err());
        }
        tokio::join!(client.close(), server.close());
        anyhow::Ok(())
    })
    .await?
}

async fn incompatible(client: &Endpoint, server: &Endpoint) -> Result<()> {
    let dial = client
        .connect_with_opts(driver::target(server), ALPN, Default::default())
        .await?;
    let incoming = server.accept().await.context("closed")?;
    let (out, received) = tokio::join!(dial, async { incoming.await });
    // Only a TLS handshake failure counts. A timeout or a routing error fails the test.
    let alert = TransportErrorCode::crypto(40);
    ensure!(
        matches!(received, Err(ConnectingError::ConnectionError {
            source: ConnectionError::TransportError(ref e), ..
        }) if e.code == alert),
        "expected local TLS handshake failure"
    );
    ensure!(
        matches!(out, Err(ConnectingError::ConnectionError {
            source: ConnectionError::ConnectionClosed(ref e), ..
        }) if e.error_code == alert),
        "expected remote TLS handshake failure"
    );
    Ok(())
}

#[tokio::test]
async fn q2_i8_hybrid_only_both_roles() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let a = driver::local().await?;
        let b = driver::local().await?;
        let classical = peer(NamedGroup::X25519, 0).await?;
        let (out, incoming) = driver::connect(&a, &b).await?;
        let (mut left, mut right) = ([0; 32], [0; 32]);
        out.export_keying_material(&mut left, b"probe", b"test")
            .map_err(|_| anyhow::anyhow!("exporter failed"))?;
        incoming
            .export_keying_material(&mut right, b"probe", b"test")
            .map_err(|_| anyhow::anyhow!("exporter failed"))?;
        ensure!(left == right);
        incompatible(&a, &classical).await?;
        incompatible(&classical, &b).await?;
        tokio::join!(a.close(), b.close(), classical.close());
        anyhow::Ok(())
    })
    .await?
}
