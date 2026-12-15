//! The only location allowed to construct a native endpoint.
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use iroh::{
    Endpoint, SecretKey,
    endpoint::{BindError, Builder, PortmapperConfig, QuicTransportConfig},
};
use rustls::NamedGroup;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::time::{sleep, timeout};
use zeroize::Zeroizing;

use super::{
    Error, Result,
    policy::{Network, Protocols},
};
use crate::{IdentityError, IdentitySource, PeerId};

pub(super) const GROUP: NamedGroup = NamedGroup::X25519MLKEM768;
pub(super) const WINDOW: u32 = 4096;
// Noq fixes stream credit at handshake. The smaller connection window
// still bounds negotiation until the session raises it on admission.
pub(super) const STREAM_WINDOW: u32 = 32 * 1024;

pub(super) struct Identity(SecretKey);

impl Identity {
    pub(super) async fn load(source: Arc<dyn IdentitySource>, expected: PeerId) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            let mut seed = Zeroizing::new([0; 32]);
            source.load_into(&mut seed).map_err(Error::Identity)?;
            let key = SecretKey::from_bytes(&seed);
            if key.public().as_bytes() != expected.as_bytes() {
                return Err(Error::Identity(IdentityError::Mismatch));
            }
            Ok(Self(key))
        })
        .await
        .map_err(|_| Error::Identity(IdentityError::Unavailable))?
    }

    #[cfg(test)]
    pub(super) fn disposable() -> Self {
        Self(SecretKey::generate())
    }

    #[cfg(test)]
    pub(super) fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    #[cfg(test)]
    pub(super) fn peer(&self) -> PeerId {
        PeerId(*self.0.public().as_bytes())
    }
}

#[derive(Clone)]
pub(super) struct Factory {
    pub(super) protocols: Protocols,
    pub(super) network: Network,
    #[cfg(test)]
    pub(super) group: NamedGroup,
    #[cfg(test)]
    pub(super) port: u16,
    #[cfg(test)]
    pub(super) tickets: usize,
}

impl Factory {
    fn port(&self) -> u16 {
        #[cfg(test)]
        if self.network == Network::Loopback {
            return self.port;
        }
        #[cfg(all(not(test), feature = "test-loopback"))]
        if self.network == Network::Loopback {
            return 0;
        }
        self.protocols.channel.port()
    }

    pub(super) async fn bind(
        &self,
        identity: &Identity,
        preferred: Option<&[SocketAddr]>,
    ) -> Result<Endpoint> {
        let first = self.addresses(self.port());
        match self.at(identity, preferred.unwrap_or(&first)).await {
            Ok(ep) => Ok(ep),
            Err(BindError::Sockets { source, .. }) if source.kind() == ErrorKind::AddrInUse => self
                .at(identity, &self.addresses(0))
                .await
                .map_err(|_| Error::Bind),
            Err(_) => Err(Error::Bind),
        }
    }

    fn addresses(&self, port: u16) -> Vec<SocketAddr> {
        match self.network {
            Network::Direct => vec![
                (Ipv4Addr::UNSPECIFIED, port).into(),
                (Ipv6Addr::UNSPECIFIED, port).into(),
            ],
            #[cfg(any(test, feature = "test-loopback"))]
            Network::Loopback => vec![(Ipv4Addr::LOCALHOST, port).into()],
        }
    }

    async fn at(
        &self,
        identity: &Identity,
        addresses: &[SocketAddr],
    ) -> Result<Endpoint, BindError> {
        #[cfg(not(test))]
        let group = GROUP;
        #[cfg(test)]
        let group = self.group;
        let mut provider = iroh::tls::default_provider();
        let groups = &mut Arc::make_mut(&mut provider).kx_groups;
        groups.retain(|kx| kx.name() == group);
        assert_eq!(groups.len(), 1, "required TLS group unavailable");

        let quic = QuicTransportConfig::builder()
            .datagram_receive_buffer_size(None)
            .datagram_send_buffer_size(0)
            .max_concurrent_uni_streams(0u32.into())
            .max_concurrent_bidi_streams(1u32.into())
            .receive_window(WINDOW.into())
            .stream_receive_window(STREAM_WINDOW.into())
            .crypto_buffer_size(WINDOW as usize)
            .send_window(64 * 1024)
            .allow_spin(false)
            .keep_alive_interval(Duration::from_secs(5))
            .max_idle_timeout(Some(Duration::from_secs(15).try_into().unwrap()))
            .build();
        #[cfg(test)]
        let tickets = self.tickets;
        #[cfg(not(test))]
        let tickets = 0;
        let mut builder = Builder::empty()
            .clear_ip_transports()
            .clear_address_lookup()
            .clear_relay_transports()
            .portmapper_config(PortmapperConfig::Disabled)
            .crypto_provider(provider)
            .keylog(false)
            .max_tls_tickets(tickets)
            .secret_key(identity.0.clone())
            .transport_config(quic)
            .alpns(self.protocols.accepted());
        for addr in addresses {
            builder = builder.bind_addr(*addr).expect("one socket per family");
        }
        builder.bind().await
    }
}

/// A successful close alone says nothing about remaining socket clones.
pub(super) async fn retire(endpoint: Endpoint) -> Result<Vec<SocketAddr>> {
    let addresses = endpoint.bound_sockets();
    endpoint.close().await;
    drop(endpoint);
    timeout(Duration::from_secs(5), async {
        loop {
            // Hold every probe at once, so the whole set was free together.
            match addresses
                .iter()
                .map(probe)
                .collect::<std::io::Result<Vec<_>>>()
            {
                Ok(_) => return Ok(addresses),
                Err(error) if error.kind() == ErrorKind::AddrInUse => {
                    sleep(Duration::from_millis(5)).await
                }
                Err(_) => return Err(Error::Cleanup),
            }
        }
    })
    .await
    .map_err(|_| Error::Cleanup)?
}

/// Bind the way the endpoint binds (netwatch): an IPv6 socket is IPv6 only.
/// A default IPv6 wildcard is dual-stack on Linux and Android, where it
/// collides with an IPv4 probe on the same port and never succeeds.
fn probe(address: &SocketAddr) -> std::io::Result<Socket> {
    let socket = Socket::new(
        Domain::for_address(*address),
        Type::DGRAM,
        Some(Protocol::UDP),
    )?;
    if address.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    socket.bind(&(*address).into())?;
    Ok(socket)
}

struct Ephemeral(Zeroizing<[u8; 32]>);

impl IdentitySource for Ephemeral {
    fn load_into(&self, dest: &mut [u8; 32]) -> std::result::Result<(), IdentityError> {
        dest.copy_from_slice(&*self.0);
        Ok(())
    }
}

pub(crate) fn public_id(source: &dyn IdentitySource) -> Result<PeerId> {
    let mut seed = Zeroizing::new([0; 32]);
    source.load_into(&mut seed).map_err(Error::Identity)?;
    Ok(PeerId(*SecretKey::from_bytes(&seed).public().as_bytes()))
}

pub(crate) fn disposable() -> Result<(PeerId, Arc<dyn IdentitySource>)> {
    let seed = crate::wire::random()?;
    let peer = PeerId(*SecretKey::from_bytes(&seed).public().as_bytes());
    Ok((peer, Arc::new(Ephemeral(seed))))
}
