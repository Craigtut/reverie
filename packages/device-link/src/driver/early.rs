//! Only this test peer enables resumption. The server uses normal settings.
use iroh::{Endpoint, EndpointAddr, EndpointId, endpoint::ZeroRttStatus};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};

use super::{
    factory::{Factory, GROUP, Identity},
    policy::{Network, Protocols, Purpose},
};
use crate::{IdentitySource, PeerId};

/// The listener allows each source two first packets a second with a burst
/// of four. A drained bucket makes it ignore the resumed handshake until
/// the client's probe timeout. By then the early packets are gone and the
/// same bytes arrive as ordinary data after the handshake. Wait for a full
/// burst so the early flight itself is what the listener processes.
const REFILL: Duration = Duration::from_millis(2200);

/// What the listener's transport gave a second stream opened in early mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Credit {
    /// Still waiting for stream credit when the observation ended.
    Withheld,
    /// The listener closed the connection before the observation ended.
    Closed,
    Granted,
}

#[derive(Debug)]
pub(crate) struct Resumed {
    /// Whether the listener's TLS layer took the early stream. `None` if the
    /// connection ended before the client could tell.
    pub(crate) accepted: Option<bool>,
    pub(crate) second_stream: Credit,
    /// Every byte the listener wrote on the control stream before closing.
    pub(crate) reply: Vec<u8>,
    /// Packets this client declared lost on the resumed connection.
    pub(crate) lost: u64,
    /// Stream frames this client sent after the first handshake bytes from
    /// the listener arrived. Until then it can hold only early keys.
    pub(crate) late_stream_frames: u64,
}

impl Resumed {
    /// The listener accepted early data, no packet was lost and every
    /// stream frame left before the client could hold ordinary keys. The
    /// frames therefore reached the listener in early packets. A late
    /// write or a retransmission after the handshake fails this check.
    pub(crate) fn delivered_early(&self) -> bool {
        self.accepted == Some(true) && self.lost == 0 && self.late_stream_frames == 0
    }
}

/// A dialer that kept a session ticket. With no identity it uses a fresh
/// key, which only an open pairing attempt lets through. A saved device's
/// own source models a peer that enabled its ticket cache while trusted.
pub(crate) struct Resumer {
    endpoint: Endpoint,
    target: EndpointAddr,
    alpn: Vec<u8>,
}

async fn frame(tx: &mut iroh::endpoint::SendStream, payload: &[u8]) {
    tx.write_all(&(payload.len() as u32).to_be_bytes())
        .await
        .unwrap();
    tx.write_all(payload).await.unwrap();
}

impl Resumer {
    /// One ordinary connection. The framed reply shows the client has
    /// processed the listener's first flight, which carries the ticket.
    pub(crate) async fn ticket(
        protocols: Protocols,
        identity: Option<(PeerId, Arc<dyn IdentitySource>)>,
        purpose: Purpose,
        server: PeerId,
        addr: SocketAddr,
        request: &[u8],
    ) -> (Self, Vec<u8>) {
        let key = match identity {
            Some((peer, source)) => Identity::load(source, peer).await.unwrap(),
            None => Identity::disposable(),
        };
        let f = Factory {
            protocols,
            network: Network::Loopback,
            group: GROUP,
            port: 0,
            tickets: 8,
        };
        let endpoint = f.bind(&key, None).await.unwrap();
        let target = EndpointAddr::new(EndpointId::from_bytes(server.as_bytes()).unwrap())
            .with_ip_addr(addr);
        let alpn = f.protocols.alpn(purpose).to_vec();
        let conn = endpoint.connect(target.clone(), &alpn).await.unwrap();
        let (mut tx, mut rx) = conn.open_bi().await.unwrap();
        frame(&mut tx, request).await;
        let mut len = [0; 4];
        rx.read_exact(&mut len).await.unwrap();
        let len = u32::from_be_bytes(len) as usize;
        assert!(len <= 4096);
        let mut reply = vec![0; len];
        rx.read_exact(&mut reply).await.unwrap();
        conn.close(0u32.into(), b"");
        (
            Self {
                endpoint,
                target,
                alpn,
            },
            reply,
        )
    }

    /// Resume in early mode and queue every frame on the control stream
    /// before the listener has answered anything on this connection.
    pub(crate) async fn resume(self, frames: &[&[u8]]) -> Resumed {
        sleep(REFILL).await;
        let resume = self
            .endpoint
            .connect_with_opts(self.target, &self.alpn, Default::default())
            .await
            .unwrap();
        let Ok(early) = resume.into_0rtt() else {
            panic!("no ticket")
        };
        let (mut tx, mut rx) = early.open_bi().await.unwrap();
        for payload in frames {
            frame(&mut tx, payload).await;
        }
        // A second 0-RTT stream must not get credit on the actual listener.
        // Ask in early mode and keep asking past the end of the handshake.
        let second = early.open_bi();
        tokio::pin!(second);
        let mut second_stream = Credit::Withheld;
        let credit = |opened: bool| {
            if opened {
                Credit::Granted
            } else {
                Credit::Closed
            }
        };
        // Before any handshake bytes arrive from the listener the client
        // holds only early keys, so a stream frame sent by then left in an
        // early packet. Sample between scheduler turns. The listener's
        // first flight cannot then arrive unobserved.
        let mut keyless_stream_frames = 0;
        let status = loop {
            let stats = early.stats();
            if stats.frame_rx.crypto == 0 {
                keyless_stream_frames = stats.frame_tx.stream;
            }
            tokio::select! {
                biased;
                opened = &mut second, if second_stream == Credit::Withheld => {
                    second_stream = credit(opened.is_ok());
                }
                status = early.handshake_completed() => break status,
                _ = tokio::task::yield_now() => {}
            }
        };
        let (accepted, resumed) = match status {
            Ok(ZeroRttStatus::Accepted(conn)) => (Some(true), Some(conn)),
            Ok(ZeroRttStatus::Rejected(conn)) => (Some(false), Some(conn)),
            Err(_) => (None, None),
        };
        if second_stream == Credit::Withheld
            && let Ok(opened) = timeout(Duration::from_millis(50), &mut second).await
        {
            second_stream = credit(opened.is_ok());
        }
        let mut reply = Vec::new();
        let mut buf = [0; 512];
        while reply.len() <= 4096
            && let Ok(Some(n)) = rx.read(&mut buf).await
        {
            reply.extend_from_slice(&buf[..n]);
        }
        if let Some(conn) = resumed {
            conn.closed().await;
        }
        let stats = early.stats();
        drop((tx, rx));
        self.endpoint.close().await;
        Resumed {
            accepted,
            second_stream,
            reply,
            lost: stats.lost_packets,
            late_stream_frames: stats.frame_tx.stream - keyless_stream_frames,
        }
    }
}

/// The pairing case. A fresh key and a listener that answers one byte.
pub(crate) async fn replay(
    protocols: Protocols,
    server: PeerId,
    addr: SocketAddr,
    frames: &[&[u8]],
) {
    let (peer, reply) = Resumer::ticket(protocols, None, Purpose::Pair, server, addr, &[7]).await;
    assert_eq!(reply, [8]);
    let seen = peer.resume(frames).await;
    assert_eq!(seen.second_stream, Credit::Withheld);
    assert!(
        seen.delivered_early(),
        "test did not exercise an accepted early stream: {seen:?}"
    );
}
