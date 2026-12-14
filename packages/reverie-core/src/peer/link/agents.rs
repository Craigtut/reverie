//! Retain the existing runtime epoch, ordered acknowledgements and destination
//! approval. A lost link only marks its own connection offline.
use super::Handoff;
use crate::ConnectionService;
use device_link::{Channel, Error, Link, LinkContext};
use reverie_peer::link;
use std::{sync::Arc, time::Duration};
use tokio::{task::spawn_blocking, time::sleep};
use uuid::Uuid;

// Each published route reserves its own cleanup capacity. A disconnect
// cannot queue unbounded repository work across repeated replacements.
static ROUTES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(64);
pub(super) struct Routes(Worker, Option<tokio::sync::SemaphorePermit<'static>>);

#[derive(Clone)]
pub(super) struct Worker {
    bridge: Arc<ConnectionService>,
    peer: Uuid,
    connection: Uuid,
    context: LinkContext,
    first: bool,
    #[cfg(all(test, feature = "device-link-loopback"))]
    pub(super) before_accept: Option<Arc<tokio::sync::Barrier>>,
    #[cfg(all(test, feature = "device-link-loopback"))]
    pub(super) after_accept: Option<Arc<tokio::sync::Barrier>>,
}

impl Routes {
    pub(super) async fn online(
        bridge: Arc<ConnectionService>,
        peer: Uuid,
        name: String,
        link: &Link,
    ) -> Result<Self, Error> {
        let slot = ROUTES.try_acquire().map_err(|_| Error::Limit)?;
        let context = link.context();
        let first = link.local() < context.peer();
        let connection = Uuid::from_bytes(*context.connection().as_bytes());
        spawn_blocking(move || {
            if !bridge.agent_link_online(peer, &name, &context) {
                return Err(Error::Retired);
            }
            Ok(Self(
                Worker {
                    bridge,
                    peer,
                    connection,
                    context,
                    first,
                    #[cfg(all(test, feature = "device-link-loopback"))]
                    before_accept: None,
                    #[cfg(all(test, feature = "device-link-loopback"))]
                    after_accept: None,
                },
                Some(slot),
            ))
        })
        .await
        .map_err(|_| Error::Offline)?
    }
    pub(super) fn worker(&self) -> Worker {
        self.0.clone()
    }
}

impl Drop for Routes {
    fn drop(&mut self) {
        let worker = self.0.clone();
        let slot = self.1.take();
        spawn_blocking(move || {
            let _slot = slot;
            if worker.context.retired() {
                worker.bridge.agent_retire_grant(
                    worker.peer,
                    Uuid::from_bytes(*worker.context.pairing().as_bytes()),
                );
            } else {
                worker.bridge.agent_offline(worker.peer, worker.connection);
            }
        });
    }
}

impl Worker {
    pub(super) async fn deliver(&self, msg: reverie_peer::agents::Exchange) -> Result<(), Error> {
        // One ordered event can be outstanding. The worker may outlive
        // the stream, so address the exact route again on delivery.
        let (queue, mut received) = Handoff::bounded(self.context.clone(), 1);
        #[cfg(all(test, feature = "device-link-loopback"))]
        if let Some(pause) = &self.before_accept {
            pause.wait().await;
            pause.wait().await;
        }
        queue.accept(msg)?;
        #[cfg(all(test, feature = "device-link-loopback"))]
        if let Some(pause) = &self.after_accept {
            pause.wait().await;
            pause.wait().await;
        }
        let owner = self.clone();
        spawn_blocking(move || {
            let item = received.blocking_recv().ok_or(Error::Offline)?;
            owner
                .bridge
                .agent_receive(owner.peer, owner.connection, item)
                .map_err(|_| Error::Protocol)
        })
        .await
        .map_err(|_| Error::Offline)?
    }

    pub(super) async fn run(self, mut stream: Channel) -> Result<(), Error> {
        let mut send = self.first;
        loop {
            if send {
                let owner = self.clone();
                let bytes = spawn_blocking(move || {
                    let exchange = owner
                        .bridge
                        .agent_exchange(owner.peer, owner.connection)
                        .ok_or(Error::Offline)?;
                    link::agents(&exchange).map_err(|_| Error::Limit)
                })
                .await
                .map_err(|_| Error::Offline)??;
                stream.write(&bytes).await.map_err(|_| Error::Offline)?;
            }
            let frame =
                tokio::time::timeout(Duration::from_secs(15), stream.read(link::AGENT_BYTES))
                    .await
                    .map_err(|_| Error::Timeout)??;
            let msg = link::read_agents(frame.bytes()).map_err(|_| Error::Protocol)?;
            self.deliver(msg).await?;
            send = true;
            if self.first {
                sleep(Duration::from_millis(80)).await;
            }
        }
    }
}
