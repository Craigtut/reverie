//! A finite, in-memory receive queue for the application boundary. These
//! synthetic records never go to the transport. The caller queues them
//! before reconnect and supplies a Link only if the real receiver yields one.
use super::{Direction, Kind, Link, opener};
use crate::{ConnectionId, wire::Bytes};

pub(in crate::pairing) struct Queued {
    frames: Vec<Bytes>,
    checks: usize,
    deliveries: usize,
}

impl Queued {
    pub(in crate::pairing) fn before_reconnect(from: Direction, kind: Kind) -> Self {
        // Fixed fixture values only. No live connection or grant is read.
        let prior = opener(&[1; 32], ConnectionId([2; 16]), kind as u8, from);
        let mut frames = vec![prior.clone()];
        // Each partial read must remain unusable. Complete the same
        // synthetic frame after each split and check the result as well.
        for split in 1..prior.len() {
            let mut prefix = Bytes::new(prior[..split].to_vec());
            frames.push(prefix.clone());
            prefix.extend_from_slice(&prior[split..]);
            frames.push(prefix);
        }
        Self {
            frames,
            checks: 0,
            deliveries: 0,
        }
    }

    pub(in crate::pairing) fn drain(&mut self, link: &Link) {
        for frame in self.frames.drain(..) {
            self.checks += 1;
            if let Ok((_kind, _slot)) = link.incoming_slot(&frame) {
                link.reserve(|| self.deliveries += 1).unwrap();
            }
        }
    }

    pub(in crate::pairing) fn assert_inert(&self, admitted: bool) {
        assert_eq!(self.checks, if admitted { 101 } else { 0 });
        assert_eq!(self.frames.is_empty(), admitted);
        assert_eq!(self.deliveries, 0);
    }
}
