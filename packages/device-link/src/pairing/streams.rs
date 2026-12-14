use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::timeout;

use super::link::Link;
use crate::{
    Role,
    driver::{
        Error, Result,
        frame::{Delivery, Frame, Reader, Stream, Writer},
        policy::Direction,
    },
    wire::{opener, transcript::verify},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Control = 1,
    Projection,
    Terminal,
    History,
    Agents,
}

impl Kind {
    fn parse(byte: u8) -> Result<Self> {
        Ok(match byte {
            1 => Self::Control,
            2 => Self::Projection,
            3 => Self::Terminal,
            4 => Self::History,
            5 => Self::Agents,
            _ => return Err(Error::Protocol),
        })
    }

    fn priority(self) -> i32 {
        match self {
            Self::Control => 8,
            Self::Agents => 6,
            Self::Terminal => 4,
            Self::Projection => 2,
            Self::History => 0,
        }
    }
}

type Counts = Arc<Mutex<HashMap<(Kind, bool), usize>>>;

#[derive(Default)]
pub(super) struct Streams {
    counts: Counts,
    #[cfg(feature = "test-loopback")]
    reset_control: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

struct Slot {
    counts: Counts,
    key: (Kind, bool),
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut counts = self.counts.lock().unwrap();
        *counts.get_mut(&self.key).unwrap() -= 1;
    }
}

pub struct Channel {
    pub(super) kind: Kind,
    stream: Stream,
    _slot: Slot,
}

/// Both halves retain the admission slot. Cancelling an in-progress frame
/// abandons that half. Do not race a read with another operation and retry it.
pub struct ReceiveHalf {
    reader: Reader,
    _slot: Arc<Slot>,
}

impl ReceiveHalf {
    pub async fn read(&mut self, max: usize) -> Result<Frame> {
        self.reader.read(max).await
    }
}

pub struct SendHalf {
    writer: Writer,
    _slot: Arc<Slot>,
}

impl SendHalf {
    pub async fn write(&mut self, bytes: &[u8]) -> std::result::Result<(), Delivery> {
        self.writer.write(bytes).await
    }

    pub async fn finish(self) -> std::result::Result<(), Delivery> {
        self.writer.finish().await
    }
}

impl Channel {
    pub fn split(self) -> (SendHalf, ReceiveHalf) {
        let slot = Arc::new(self._slot);
        (
            SendHalf {
                writer: self.stream.writer,
                _slot: slot.clone(),
            },
            ReceiveHalf {
                reader: self.stream.reader,
                _slot: slot,
            },
        )
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub async fn read(&mut self, max: usize) -> Result<Frame> {
        self.stream.reader.read(max).await
    }

    pub async fn write(&mut self, data: &[u8]) -> std::result::Result<(), Delivery> {
        self.stream.writer.write(data).await
    }

    pub async fn finish(self) -> std::result::Result<(), Delivery> {
        self.stream.writer.finish().await
    }
}

impl Link {
    /// Interrupt the first application frame on the next outgoing control
    /// stream. The receiver fires once the native writer accepts a prefix.
    #[cfg(feature = "test-loopback")]
    #[doc(hidden)]
    pub fn reset_control_after_prefix(&mut self) -> Result<tokio::sync::oneshot::Receiver<()>> {
        if !self
            .live
            .observed_route
            .is_some_and(|addr| addr.ip().is_loopback())
        {
            return Err(Error::Policy);
        }
        let (signal, observed) = tokio::sync::oneshot::channel();
        *self.streams.reset_control.get_mut().unwrap() = Some(signal);
        Ok(observed)
    }

    fn slot(&self, kind: Kind, outgoing: bool) -> Result<Slot> {
        let (sender, receiver, smaller) = if outgoing {
            (self.local_role, self.remote_role, self.local < self.peer)
        } else {
            (self.remote_role, self.local_role, self.peer < self.local)
        };
        let allowed = match kind {
            Kind::Control | Kind::Terminal | Kind::History => {
                sender != Role::AcceptOnly && matches!(receiver, Role::Both | Role::AcceptOnly)
            }
            Kind::Projection => {
                matches!(sender, Role::Both | Role::AcceptOnly) && receiver != Role::AcceptOnly
            }
            Kind::Agents => sender == Role::Both && receiver == Role::Both && smaller,
        };
        if !allowed {
            return Err(Error::Direction);
        }
        let cap = match kind {
            Kind::Terminal => 8,
            Kind::History => 4,
            _ => 1,
        };
        let key = (
            kind,
            outgoing && matches!(kind, Kind::Control | Kind::Projection),
        );
        let mut counts = self.streams.counts.lock().unwrap();
        let n = counts.entry(key).or_default();
        if *n >= cap {
            return Err(Error::Limit);
        }
        *n += 1;
        Ok(Slot {
            counts: self.streams.counts.clone(),
            key,
        })
    }

    pub async fn open(&self, kind: Kind) -> Result<Channel> {
        let slot = self.slot(kind, true)?;
        let mut stream = timeout(
            Duration::from_secs(10),
            self.live.stream(true, kind.priority()),
        )
        .await
        .map_err(|_| Error::Timeout)??;
        let header = opener(&self.send, self.id(), kind as u8, self.direction);
        stream
            .writer
            .write(&header)
            .await
            .map_err(|_| Error::Offline)?;
        #[cfg(feature = "test-loopback")]
        if kind == Kind::Control {
            stream.writer.reset_after_prefix = self.streams.reset_control.lock().unwrap().take();
        }
        self.reserve(|| Channel {
            kind,
            stream,
            _slot: slot,
        })
    }

    fn incoming_slot(&self, raw: &[u8]) -> Result<(Kind, Slot)> {
        if raw.len() != 51 {
            return Err(Error::Malformed);
        }
        let kind = Kind::parse(raw[49])?;
        let from = match self.direction {
            Direction::Dial => Direction::Accept,
            Direction::Accept => Direction::Dial,
        };
        verify(raw, &opener(&self.receive, self.id(), kind as u8, from))?;
        let slot = self.slot(kind, false)?;
        Ok((kind, slot))
    }

    pub async fn accept(&self) -> Result<Channel> {
        let mut stream = self.live.stream(false, 0).await?;
        let header = timeout(Duration::from_secs(10), stream.reader.read(51))
            .await
            .map_err(|_| Error::Timeout)??;
        let (kind, slot) = self.incoming_slot(header.bytes())?;
        stream.writer.priority(kind.priority()).await?;
        self.reserve(|| Channel {
            kind,
            stream,
            _slot: slot,
        })
    }
}

#[cfg(test)]
pub(super) mod queued;
