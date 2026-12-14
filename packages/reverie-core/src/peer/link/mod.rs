//! Owner operations over an admitted device link. All queues are per
//! connection. Only the exact grant that opened them can add work.
mod handoff;
pub use handoff::Handoff;

#[cfg(all(test, feature = "device-link-loopback"))]
mod tests;

mod agents;
mod owner;
mod sessions;
pub(super) use handoff::commit;
pub use owner::Owner;
pub use sessions::DesktopSessions;
mod terminal;
pub use terminal::{Attach, AttachmentLease, HostReply, TerminalPermit};
