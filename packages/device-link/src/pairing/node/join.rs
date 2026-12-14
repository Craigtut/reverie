//! Stagger only native handshakes. Exactly one candidate can reach the
//! pairing or admission codec, even when several addresses reach the same host.
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    task::JoinSet,
    time::{Instant, sleep_until},
};

use super::super::attempt::Attempt;
use crate::driver::{
    Error, Result,
    policy::Purpose,
    screen::Dial,
    session::{Candidate, Negotiation, Pair},
    supervisor::Driver,
};

const STAGGER: Duration = Duration::from_millis(250);
pub(super) const PARALLEL: usize = 4;

pub(super) async fn select(
    driver: &Arc<Driver>,
    attempt: &Attempt,
    addresses: &[SocketAddr],
) -> Result<Negotiation<Pair>> {
    let candidate = race(
        driver,
        addresses,
        attempt.host,
        Purpose::Pair,
        attempt.stop.child_token(),
        attempt.until,
        || attempt.check(),
    )
    .await?;
    match candidate {
        Candidate::Pair(session) => Ok(session),
        _ => Err(Error::Protocol),
    }
}

pub(super) async fn reconnect(
    driver: &Arc<Driver>,
    request: &super::reconnect::Outbound,
) -> Result<Negotiation<crate::driver::session::Link>> {
    let candidate = race(
        driver,
        &request.batch,
        request.target.peer,
        Purpose::Link,
        request.cancel.child_token(),
        Instant::now() + Duration::from_secs(11),
        || Ok(()),
    )
    .await?;
    match candidate {
        Candidate::Link(session) if !request.cancel.is_cancelled() => Ok(session),
        Candidate::Link(_) => Err(Error::Cancelled),
        _ => Err(Error::Protocol),
    }
}

async fn race(
    driver: &Arc<Driver>,
    addresses: &[SocketAddr],
    peer: crate::PeerId,
    purpose: Purpose,
    cancel: tokio_util::sync::CancellationToken,
    until: Instant,
    check: impl Fn() -> Result<()>,
) -> Result<Candidate> {
    let mut pending = JoinSet::new();
    let mut next = 0;
    let mut due = Instant::now();
    let mut last = Error::Route;

    let result = loop {
        if let Err(error) = check() {
            break Err(error);
        }
        if next == addresses.len() && pending.is_empty() {
            break Err(last);
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Err(Error::Cancelled),
            _ = sleep_until(until) => break Err(Error::Timeout),
            result = pending.join_next(), if !pending.is_empty() => {
                match result {
                    Some(Ok(Ok(session))) => break Ok(session),
                    Some(Ok(Err(error))) => last = error,
                    _ => break Err(Error::Cleanup),
                }
                if pending.is_empty() {
                    due = Instant::now();
                }
            }
            _ = sleep_until(due), if next < addresses.len() && pending.len() < PARALLEL => {
                let driver = driver.clone();
                let dial = Dial {
                    id: next as u64,
                    peer,
                    purpose,
                    address: addresses[next],
                    cancelled: cancel.clone(),
                };
                pending.spawn(async move {
                    let id=dial.id;
                    let response=driver.dial(dial).await;
                    if response.id!=id {return Err(Error::Protocol);}
                    response.result
                });
                next += 1;
                due = Instant::now() + STAGGER;
            }
        }
    };
    cancel.cancel();
    while pending.join_next().await.is_some() {}
    result
}
