//! Stagger only native handshakes. Exactly one candidate can reach the
//! pairing codec, even when several addresses reach the same host.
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
const PARALLEL: usize = 4;

pub(super) async fn select(
    driver: &Arc<Driver>,
    attempt: &Attempt,
    addresses: &[SocketAddr],
) -> Result<Negotiation<Pair>> {
    let mut pending = JoinSet::new();
    let mut next = 0;
    let mut due = Instant::now();
    let mut last = Error::Route;
    let cancel = attempt.stop.child_token();
    let result = loop {
        if let Err(error) = attempt.check() {
            break Err(error);
        }
        if next == addresses.len() && pending.is_empty() {
            break Err(last);
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Err(Error::Cancelled),
            _ = sleep_until(attempt.until) => break Err(Error::Timeout),
            result = pending.join_next(), if !pending.is_empty() => {
                match result {
                    Some(Ok(Ok(Candidate::Pair(session)))) => break Ok(session),
                    Some(Ok(Ok(_))) => break Err(Error::Protocol),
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
                    peer: attempt.host,
                    purpose: Purpose::Pair,
                    address: addresses[next],
                    cancelled: cancel.clone(),
                };
                pending.spawn(async move { driver.dial(dial).await.result });
                next += 1;
                due = Instant::now() + STAGGER;
            }
        }
    };
    cancel.cancel();
    while pending.join_next().await.is_some() {}
    result
}
