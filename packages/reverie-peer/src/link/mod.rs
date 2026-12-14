//! Reverie payloads on already-admitted, typed device channels. The native
//! opener and per-kind stream credits are enforced inside device-link.
mod codec;
mod frame;
pub use frame::frame_header;
mod profile;
mod terminal;

pub use codec::*;
pub use device_link::Kind;
pub use profile::*;
pub use terminal::*;
