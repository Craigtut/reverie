//! Direct device connections. The native driver is private to the pairing layer.
//!
//! Only an admitted [Link] can open an application stream. These examples
//! exercise the private boundaries from a separate consumer crate (I13).
//!
//! ```compile_fail,E0599
//! fn before_review(offer: device_link::Invitation) {
//!     let _ = offer.open(device_link::Kind::Control);
//! }
//! ```
//! ```compile_fail,E0521
//! fn keep_display(offer: &device_link::Invitation) -> &str {
//!     let mut keep = None;
//!     offer.display(|text| keep = Some(text)).unwrap();
//!     keep.unwrap()
//! }
//! ```
//! ```compile_fail,E0599
//! fn before_saving(review: device_link::Review) {
//!     let _ = review.open(device_link::Kind::Control);
//! }
//! ```
//! ```compile_fail,E0599
//! fn during_preface(binding: &device_link::Binding) {
//!     let _ = binding.open(device_link::Kind::Control);
//! }
//! ```
//! ```compile_fail,E0603
//! fn private_driver() { use device_link::driver::session::Negotiation; }
//! ```
//! ```compile_fail,E0616
//! fn raw_transport(link: device_link::Link) { let _ = link.live; }
//! ```
//! ```compile_fail,E0616
//! fn leak(identity: device_link::Identity) { let _ = identity.source; }
//! ```
//! ```compile_fail,E0616
//! fn raw_stream(channel: device_link::Channel) { let _ = channel.stream; }
//! ```
#![forbid(unsafe_code)]

mod driver;
mod pairing;
mod wire;

pub use driver::{
    Error,
    frame::{Delivery, Frame},
    policy::{Channel as ReleaseChannel, Network, Role},
};
pub use pairing::{
    Rejected, Validator,
    attempt::{AttemptProgress, Phase, Review, Status as AttemptStatus},
    link::{Link, LinkContext},
    node::{
        Config, Discovery, Identity, Invitation, Join, LearnedRoutes, LinkReceiver, PairedNode,
        Removal, Snapshot, Status,
    },
    routes::Target as RouteTarget,
    streams::{Channel, Kind, ReceiveHalf, SendHalf},
    trust::{
        Binding, CommitPermit, List, Outcome, Record, SavedGrant, State, StoreError, TrustStatus,
        TrustStore,
    },
};
pub use wire::profile::Enrollment;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct AttemptId([u8; 16]);

impl AttemptId {
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

use std::fmt;

/// Public installation key. Diagnostic output never prints the key.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PeerId([u8; 32]);

impl PeerId {
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self, IdentityError> {
        driver::validate_id(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PeerId(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    Missing,
    Locked,
    Corrupt,
    Mismatch,
    Unavailable,
}

/// An installation and channel specific source. The driver provides and wipes
/// the scratch space. A failed read must never provision a replacement.
pub trait IdentitySource: Send + Sync + 'static {
    fn load_into(&self, destination: &mut [u8; 32]) -> Result<(), IdentityError>;
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PairingId([u8; 16]);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionId([u8; 16]);

impl PairingId {
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl ConnectionId {
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "device link error ({self:?})")
    }
}
impl std::error::Error for Error {}
