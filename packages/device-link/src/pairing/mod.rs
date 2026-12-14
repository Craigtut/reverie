pub(crate) mod attempt;
pub(crate) mod trust;

mod ceremony;
mod exchange;
pub(crate) mod link;
pub(crate) mod routes;
pub(crate) mod streams;

use std::sync::Arc;

use crate::{
    PeerId,
    driver::{Error, Result, policy::Protocols},
    wire::profile::Enrollment,
};
use attempt::Attempts;
use trust::{Binding, Trust};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    Policy,
    /// The approved application identity matched but its version did not.
    /// Local display only. Never send this reason to the peer.
    VersionMismatch,
}

/// Callbacks receive only authenticated context and bounded, decoded data.
/// Local policy must validate the application's own identity and role here.
pub trait Validator: Send + Sync + 'static {
    fn enroll(&self, peer: PeerId, profile: &Enrollment) -> std::result::Result<Binding, Rejected>;
    fn preface(
        &self,
        peer: PeerId,
        binding: &Binding,
        received: &[u8],
    ) -> std::result::Result<(), Rejected>;
}

pub(crate) struct Engine {
    #[cfg(test)]
    pub(crate) drop_message: Option<u8>,
    pub(crate) local: PeerId,
    pub(crate) protocols: Protocols,
    pub(crate) profile: Enrollment,
    pub(crate) preface: Vec<u8>,
    pub(crate) validators: Arc<dyn Validator>,
    callbacks: Callbacks,
    pub(crate) trust: Trust,
    pub(crate) attempts: Attempts,
}

const MAX_CALLBACKS: u32 = 32;

// Blocking validators cannot be aborted. Capacity travels with the actual
// callback, even after its async waiter has timed out or been cancelled.
struct Callbacks(Arc<tokio::sync::Semaphore>);

impl Default for Callbacks {
    fn default() -> Self {
        Self(Arc::new(tokio::sync::Semaphore::new(
            MAX_CALLBACKS as usize,
        )))
    }
}

impl Callbacks {
    async fn run<T: Send + 'static>(
        &self,
        call: impl FnOnce() -> std::result::Result<T, Rejected> + Send + 'static,
    ) -> Result<T> {
        let permit = self
            .0
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Deferred)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            call()
        })
        .await
        .map_err(|_| Error::Policy)?
        .map_err(|reason| match reason {
            Rejected::Policy => Error::Policy,
            Rejected::VersionMismatch => Error::VersionMismatch,
        })
    }

    async fn drain(&self) {
        // The service has joined all submitters before reaching this point.
        let _all = self
            .0
            .acquire_many(MAX_CALLBACKS)
            .await
            .expect("callback pool stays open");
    }
}

impl Engine {
    async fn validate(&self, peer: PeerId, profile: &Enrollment) -> Result<Binding> {
        let validator = self.validators.clone();
        let input = profile.clone();
        let value = self
            .callbacks
            .run(move || validator.enroll(peer, &input))
            .await?;
        self.trust.check_binding(peer, &value).await?;
        Ok(value)
    }
}

pub(crate) mod node;
#[cfg(test)]
mod tests;
