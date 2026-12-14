//! Only the disposable probe driver constructs endpoints.
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use iroh::{
    Endpoint, SecretKey,
    endpoint::{BindError, Builder, Connection, PortmapperConfig, QuicTransportConfig},
};
use noq::crypto::rustls::HandshakeData;
use rustls::NamedGroup;

pub const ALPN: &[u8] = b"probe/local/1";
const HYBRID: NamedGroup = NamedGroup::X25519MLKEM768;

async fn factory(
    key: SecretKey,
    group: NamedGroup,
    tickets: usize,
    addresses: &[SocketAddr],
) -> Result<Endpoint, BindError> {
    let mut provider = iroh::tls::default_provider();
    let groups = &mut Arc::make_mut(&mut provider).kx_groups;
    groups.retain(|candidate| candidate.name() == group);
    assert_eq!(groups.len(), 1);

    let transport = QuicTransportConfig::builder()
        .datagram_receive_buffer_size(None)
        .datagram_send_buffer_size(0)
        .max_concurrent_uni_streams(0u32.into())
        .max_concurrent_bidi_streams(2u32.into())
        .stream_receive_window(4096u32.into())
        .receive_window(4096u32.into())
        .keep_alive_interval(Duration::from_secs(5))
        .max_idle_timeout(Some(Duration::from_secs(15).try_into().unwrap()))
        .build();
    let mut builder = Builder::empty()
        .secret_key(key)
        .crypto_provider(provider)
        .clear_ip_transports()
        .clear_relay_transports()
        .clear_address_lookup()
        .portmapper_config(PortmapperConfig::Disabled)
        .keylog(false)
        .max_tls_tickets(tickets)
        .transport_config(transport)
        .alpns(vec![ALPN.to_vec()]);
    for addr in addresses {
        builder = builder.bind_addr(*addr).expect("one socket per family");
    }
    builder.bind().await
}

#[cfg(test)]
pub async fn dual(key: SecretKey, port: u16) -> Result<Endpoint, BindError> {
    factory(
        key,
        HYBRID,
        0,
        &[
            (Ipv4Addr::UNSPECIFIED, port).into(),
            (std::net::Ipv6Addr::UNSPECIFIED, port).into(),
        ],
    )
    .await
}

#[cfg(test)]
pub async fn peer(group: NamedGroup, tickets: usize) -> Result<Endpoint, BindError> {
    factory(
        SecretKey::generate(),
        group,
        tickets,
        &[(Ipv4Addr::LOCALHOST, 0).into()],
    )
    .await
}

#[cfg(test)]
pub async fn local() -> Result<Endpoint, BindError> {
    bind(SecretKey::generate(), 0).await
}

pub async fn bind(key: SecretKey, port: u16) -> Result<Endpoint, BindError> {
    factory(key, HYBRID, 0, &[(Ipv4Addr::LOCALHOST, port).into()]).await
}

pub fn socket(ep: &Endpoint) -> SocketAddr {
    let bound = ep.bound_sockets();
    assert_eq!(bound.len(), 1);
    assert!(bound[0].ip().is_loopback());
    bound[0]
}

#[cfg(test)]
pub fn target(ep: &Endpoint) -> iroh::EndpointAddr {
    iroh::EndpointAddr::new(ep.id()).with_ip_addr(socket(ep))
}

pub fn negotiated_group(data: Option<Box<dyn std::any::Any>>) -> Result<NamedGroup> {
    let data = data
        .context("missing handshake")?
        .downcast::<HandshakeData>()
        .ok()
        .context("unknown TLS backend")?;
    data.negotiated_key_exchange_group
        .context("missing negotiated group")
}

#[test]
fn q2_i8_missing_or_unknown_handshake_fails_closed() {
    assert!(negotiated_group(None).is_err());
    assert!(negotiated_group(Some(Box::new(HYBRID))).is_err());
}

pub fn check(conn: &Connection) -> Result<()> {
    ensure!(negotiated_group(conn.handshake_data())? == HYBRID);
    ensure!(conn.alpn() == ALPN);
    ensure!(conn.max_datagram_size().is_none());
    Ok(())
}

#[cfg(test)]
pub async fn connect(client: &Endpoint, server: &Endpoint) -> Result<(Connection, Connection)> {
    let (dialed, accepted) = tokio::join!(client.connect(target(server), ALPN), async {
        server
            .accept()
            .await
            .context("listener closed")?
            .await
            .map_err(anyhow::Error::from)
    });
    let (dialed, accepted) = (dialed?, accepted?);
    check(&dialed)?;
    check(&accepted)?;
    ensure!(dialed.remote_id() == server.id() && accepted.remote_id() == client.id());
    Ok((dialed, accepted))
}
