//! Passive hints only. This adapter is never registered as an Iroh resolver.
//! The upstream cache precedes our filters (see WP3 in the evidence file).
use iroh::address_lookup::{AddressLookup, EndpointData};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, net::SocketAddr, time::Duration};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, timeout},
};
use tokio_stream::StreamExt;

use super::{
    Error, Result,
    policy::{Channel, Network, Protocols, Purpose, Role},
};
use crate::PeerId;

fn service_name(protocols: &Protocols) -> String {
    let scope = match protocols.channel {
        Channel::Production => "dlp",
        Channel::Development => "dld",
    };
    let digest = Sha256::digest(protocols.alpn(Purpose::Link));
    let value = u64::from_be_bytes(digest[..8].try_into().unwrap()) >> 16;
    format!("{scope}{value:012x}")
}

pub(crate) struct Sighting {
    pub(crate) peer: PeerId,
    pub(crate) routes: Vec<SocketAddr>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Interests {
    pub(crate) peers: Vec<PeerId>,
    pub(crate) routes: Vec<SocketAddr>,
}

impl Interests {
    fn published(&self, role: Role, network: Network) -> BTreeSet<SocketAddr> {
        if role == Role::DialOnly || self.peers.is_empty() {
            return BTreeSet::new();
        }
        self.routes
            .iter()
            .filter_map(|addr| network.route(*addr).ok())
            .take(16)
            .collect()
    }

    fn filter(&self, event: DiscoveryEvent, network: Network) -> Option<Sighting> {
        let (id, info) = match event {
            DiscoveryEvent::Discovered { endpoint_info, .. } => {
                (endpoint_info.endpoint_id, Some(endpoint_info))
            }
            DiscoveryEvent::Expired { endpoint_id } => (endpoint_id, None),
            _ => return None,
        };
        let peer = PeerId(*id.as_bytes());
        if !self.peers.contains(&peer) {
            return None;
        }
        let routes = info
            .iter()
            .flat_map(|info| info.ip_addrs())
            .take(16)
            .filter_map(|addr| network.route(*addr).ok())
            .collect();
        Some(Sighting { peer, routes })
    }
}

pub(crate) struct Browser {
    interests: watch::Sender<Interests>,
    events: mpsc::Receiver<Sighting>,
    stopped: oneshot::Receiver<()>,
    started: Instant,
}

impl Browser {
    // Both stock discovery libraries abort on drop without a join handle.
    // Own their task lifetime separately from the caller's long-lived runtime.
    pub(crate) async fn start(
        local: PeerId,
        protocols: &Protocols,
        network: Network,
        initial: Interests,
    ) -> Result<Self> {
        let id =
            iroh::EndpointId::from_bytes(local.as_bytes()).map_err(|_| Error::Authentication)?;
        let role = protocols.role;
        let name = service_name(protocols);
        let (interests, mut changes) = watch::channel(initial);
        let (output, events) = mpsc::channel(16);
        let (ready, started) = oneshot::channel();
        let (done, stopped) = oneshot::channel();
        std::thread::Builder::new().name("device-link-mdns".into()).spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                runtime.block_on(async move {
                    let Ok(lookup) = MdnsAddressLookup::builder().advertise(role != Role::DialOnly)
                        .service_name(name).build(id) else {return};
                    let Ok(mut events) = timeout(Duration::from_secs(2), lookup.subscribe()).await else {return};
                    if ready.send(()).is_err() {return;}
                    let mut advertised = BTreeSet::new();
                    loop {
                        let next = changes.borrow_and_update().published(role, network);
                        if next != advertised {
                            lookup.publish(&EndpointData::from(next.clone()));
                            advertised = next;
                        }
                        loop {
                            tokio::select! {
                                biased;
                                change = changes.changed() => {
                                    if change.is_err() { return; }
                                    break;
                                }
                                event = events.next() => {
                                    let Some(event) = event else {return;};
                                    if let Some(hint) = changes.borrow().filter(event, network) {
                                        let _ = output.try_send(hint);
                                    }
                                }
                            }
                        }
                    }
                });
            }
            // Runtime drop has destroyed the lookup and its child tasks.
            let _ = done.send(());
        }).map_err(|_| Error::Offline)?;
        if started.await.is_err() {
            stopped.await.map_err(|_| Error::Cleanup)?;
            return Err(Error::Offline);
        }
        Ok(Self {
            interests,
            events,
            stopped,
            started: Instant::now(),
        })
    }

    pub(crate) fn update(&self, next: Interests) {
        self.interests.send_if_modified(|current| {
            if *current == next {
                return false;
            }
            *current = next;
            true
        });
    }

    // Release upstream state periodically even if no interface changes.
    // This limits lifetime, not the size of a burst inside that interval.
    pub(crate) fn expired(&self) -> bool {
        self.started.elapsed() >= Duration::from_secs(600)
    }

    pub(crate) async fn next(&mut self) -> Option<Sighting> {
        self.events.recv().await
    }

    pub(crate) async fn shutdown(self) -> Result<()> {
        drop(self.interests);
        self.stopped.await.map_err(|_| Error::Cleanup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i5_i9_only_active_listeners_publish_filtered_direct_addresses() {
        let mut interests = Interests {
            peers: Vec::new(),
            routes: vec![
                "192.168.0.2:1".parse().unwrap(),
                "127.0.0.1:1".parse().unwrap(),
            ],
        };
        assert!(interests.published(Role::Both, Network::Direct).is_empty());
        let peer = super::super::disposable_source().0;
        let expired = || DiscoveryEvent::Expired {
            endpoint_id: iroh::EndpointId::from_bytes(peer.as_bytes()).unwrap(),
        };
        assert!(interests.filter(expired(), Network::Direct).is_none());
        interests.peers.push(peer);
        assert!(
            interests
                .filter(expired(), Network::Direct)
                .unwrap()
                .routes
                .is_empty()
        );
        assert!(
            interests
                .published(Role::DialOnly, Network::Direct)
                .is_empty()
        );
        assert_eq!(
            interests.published(Role::Both, Network::Direct),
            BTreeSet::from([interests.routes[0]])
        );
    }

    #[test]
    fn i12_discovery_names_are_scoped_and_legal_dns_sd_labels() {
        let name = |app, channel| service_name(&Protocols::new(app, channel, Role::Both).unwrap());
        let dev = name("example", Channel::Development);
        assert_ne!(dev, name("example", Channel::Production));
        assert_ne!(dev, name("another", Channel::Development));
        assert_eq!(dev.len(), 15);
        assert!(dev.bytes().all(|c| c.is_ascii_alphanumeric()));
    }
}

#[cfg(test)]
mod live;
