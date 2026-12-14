mod budget;
mod factory;
pub(crate) mod frame;
pub(crate) mod gate;
pub(crate) mod policy;
pub(crate) mod screen;
pub(crate) mod session;
pub(crate) mod supervisor;

use crate::{IdentityError, PeerId};

pub(super) fn validate_id(bytes: [u8; 32]) -> Result<PeerId, IdentityError> {
    iroh::EndpointId::from_bytes(&bytes)
        .map(|_| PeerId(bytes))
        .map_err(|_| IdentityError::Corrupt)
}

/// Only classified failures cross the native boundary. Transport errors can
/// contain addresses or peer-controlled text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Identity(IdentityError),
    Bind,
    Cleanup,
    Route,
    Policy,
    VersionMismatch,
    Protocol,
    Direction,
    UnknownPeer,
    Authentication,
    Group,
    Cancelled,
    Deferred,
    Refused,
    Timeout,
    Offline,
    Retired,
    Limit,
    Malformed,
    Store,
    Uncertain,
}

pub(crate) type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn disposable_source() -> (PeerId, std::sync::Arc<dyn crate::IdentitySource>) {
    struct Source(factory::Identity);
    impl crate::IdentitySource for Source {
        fn load_into(&self, dst: &mut [u8; 32]) -> Result<(), IdentityError> {
            dst.copy_from_slice(&*self.0.seed());
            Ok(())
        }
    }
    let key = factory::Identity::disposable();
    (key.peer(), std::sync::Arc::new(Source(key)))
}

#[cfg(test)]
pub(crate) mod early;

pub(crate) use factory::{disposable, public_id};
#[cfg(feature = "discovery")]
pub(crate) mod discovery;
