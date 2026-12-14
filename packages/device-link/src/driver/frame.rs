//! Native halves live exclusively in the connection task tree. Dropping a
//! request midway abandons the stream rather than resuming at a new boundary.
use std::{future::poll_fn, pin::Pin, sync::Arc, task::Poll, time::Duration};

use iroh::endpoint::{RecvStream, SendStream};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};
use zeroize::Zeroizing;

use super::{
    Error, Result,
    budget::{Budget, Charge, MAX_FRAME},
    factory::WINDOW,
    gate::Epoch,
    session::Access,
};
use crate::PeerId;

const SLICE: usize = 512;
const RESET: u32 = 1;
const FRAME_TIME: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Unsent(Error),
    PossiblySent(Error),
}

pub struct Frame {
    data: Zeroizing<Vec<u8>>,
    _charge: Charge,
    #[cfg(feature = "test-loopback")]
    reset_after_prefix: Option<oneshot::Sender<()>>,
}

impl Frame {
    pub fn bytes(&self) -> &[u8] {
        self.data.as_slice()
    }
}

#[derive(Clone)]
pub(super) struct Limits {
    pub(super) peer: PeerId,
    pub(super) budget: Budget,
    pub(super) access: Arc<Access>,
    pub(super) control: bool,
}

impl Limits {
    fn frame(&self, len: usize) -> Result<Frame> {
        if self.control && len > WINDOW as usize - 4 {
            return Err(Error::Limit);
        }
        let charge = self.budget.charge(self.peer, len)?;
        Ok(Frame {
            data: Zeroizing::new(vec![0; len]),
            _charge: charge,
            #[cfg(feature = "test-loopback")]
            reset_after_prefix: None,
        })
    }
}

type Sent = std::result::Result<(), Delivery>;
enum Write {
    Frame(Frame),
    Priority(i32),
    Finish,
}
type WriteRequest = (Write, oneshot::Sender<Sent>);
type ReadRequest = (
    usize,
    Option<tokio::sync::watch::Receiver<Epoch>>,
    oneshot::Sender<Result<(Frame, Option<Epoch>)>>,
);

pub(crate) struct Writer {
    limits: Limits,
    tx: mpsc::Sender<WriteRequest>,
    #[cfg(feature = "test-loopback")]
    pub(crate) reset_after_prefix: Option<oneshot::Sender<()>>,
}

pub(crate) struct Reader {
    access: Arc<Access>,
    tx: mpsc::Sender<ReadRequest>,
}

pub(crate) struct Stream {
    pub(crate) writer: Writer,
    pub(crate) reader: Reader,
}

impl Writer {
    pub(crate) async fn write(&mut self, bytes: &[u8]) -> Sent {
        self.limits.access.check().map_err(Delivery::Unsent)?;
        let mut frame = self.limits.frame(bytes.len()).map_err(Delivery::Unsent)?;
        frame.data.copy_from_slice(bytes);
        #[cfg(feature = "test-loopback")]
        {
            frame.reset_after_prefix = self.reset_after_prefix.take();
        }
        self.request(Write::Frame(frame)).await
    }

    pub(crate) async fn finish(self) -> Sent {
        // Losing the worker before finish cannot rule out delivery of
        // frames that this stream already accepted.
        self.request(Write::Finish)
            .await
            .map_err(|error| match error {
                Delivery::Unsent(e) | Delivery::PossiblySent(e) => Delivery::PossiblySent(e),
            })
    }

    pub(crate) async fn priority(&mut self, priority: i32) -> Result<()> {
        self.request(Write::Priority(priority))
            .await
            .map_err(|_| Error::Offline)
    }

    async fn request(&self, frame: Write) -> Sent {
        let (reply, done) = oneshot::channel();
        self.tx
            .try_send((frame, reply))
            .map_err(|_| Delivery::Unsent(Error::Retired))?;
        // A lost worker acknowledgement cannot establish that no bytes left.
        done.await
            .unwrap_or(Err(Delivery::PossiblySent(Error::Retired)))
    }
}

impl Reader {
    pub(crate) async fn read(&mut self, max: usize) -> Result<Frame> {
        self.read_in(max, None).await.map(|(frame, _)| frame)
    }

    /// If requested, stamp the network generation at the first byte. A
    /// partial report cannot carry an address across a path change.
    pub(crate) async fn read_in(
        &mut self,
        max: usize,
        network: Option<tokio::sync::watch::Receiver<Epoch>>,
    ) -> Result<(Frame, Option<Epoch>)> {
        self.access.check()?;
        let (reply, done) = oneshot::channel();
        self.tx
            .try_send((max.min(MAX_FRAME), network, reply))
            .map_err(|_| Error::Retired)?;
        let frame = done.await.map_err(|_| Error::Offline)??;
        self.access.check()?;
        Ok(frame)
    }
}

struct NativeWriter {
    stream: SendStream,
    finished: bool,
}

impl Drop for NativeWriter {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.stream.reset(RESET.into());
        }
    }
}

impl NativeWriter {
    async fn write(
        &mut self,
        access: &Access,
        frame: &mut Frame,
        started: &mut bool,
    ) -> Result<()> {
        let header = (frame.data.len() as u32).to_be_bytes();
        for mut part in [header.as_slice(), frame.data.as_slice()] {
            // Admit the real header and a single byte of the payload. The
            // normal failure path reports delivery and drops the writer.
            #[cfg(feature = "test-loopback")]
            let reset = if *started && part.len() > 1 {
                frame.reset_after_prefix.take()
            } else {
                None
            };
            #[cfg(feature = "test-loopback")]
            if reset.is_some() {
                part = &part[..1];
            }
            while !part.is_empty() {
                let slice = &part[..part.len().min(SLICE)];
                let n = poll_fn(|cx| {
                    match access.reserve(|| Pin::new(&mut self.stream).poll_write(cx, slice)) {
                        Ok(Poll::Ready(Ok(n))) if n > 0 => Poll::Ready(Ok(n)),
                        Ok(Poll::Pending) => Poll::Pending,
                        Err(error) => Poll::Ready(Err(error)),
                        _ => Poll::Ready(Err(Error::Offline)),
                    }
                })
                .await?;
                *started = true;
                part = &part[n..];
            }
            #[cfg(feature = "test-loopback")]
            if let Some(signal) = reset {
                let _ = signal.send(());
                return Err(Error::Offline);
            }
        }
        Ok(())
    }

    async fn serve(mut self, limits: Limits, mut rx: mpsc::Receiver<WriteRequest>) {
        let mut remaining = WINDOW as usize;
        while let Some((frame, mut reply)) = rx.recv().await {
            if reply.is_closed() {
                return;
            }
            let mut frame = match frame {
                Write::Frame(frame) => frame,
                Write::Priority(priority) => {
                    let result = self
                        .stream
                        .set_priority(priority)
                        .map_err(|_| Delivery::Unsent(Error::Offline));
                    if reply.send(result).is_err() || result.is_err() {
                        return;
                    }
                    continue;
                }
                Write::Finish => {
                    let result = limits
                        .access
                        .reserve(|| self.stream.finish())
                        .and_then(|r| r.map_err(|_| Error::Offline));
                    self.finished = result.is_ok();
                    let _ = reply.send(result.map_err(Delivery::PossiblySent));
                    return;
                }
            };
            if limits.control && !limits.access.admitted() {
                let Some(left) = remaining.checked_sub(4 + frame.data.len()) else {
                    let _ = reply.send(Err(Delivery::Unsent(Error::Limit)));
                    return;
                };
                remaining = left;
            }
            let mut started = false;
            let result = tokio::select! {
                biased;
                _ = reply.closed() => return,
                r = timeout(FRAME_TIME, self.write(&limits.access, &mut frame, &mut started)) =>
                    r.unwrap_or(Err(Error::Timeout)),
            };
            let outcome = result.map_err(|e| {
                if started {
                    Delivery::PossiblySent(e)
                } else {
                    Delivery::Unsent(e)
                }
            });
            if reply.send(outcome).is_err() || outcome.is_err() {
                return;
            }
        }
    }
}

async fn receive(
    stream: &mut RecvStream,
    limits: &Limits,
    remaining: &mut usize,
    max: usize,
    mut header: [u8; 4],
) -> Result<Frame> {
    stream
        .read_exact(&mut header[1..])
        .await
        .map_err(|_| Error::Offline)?;
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > max {
        return Err(Error::Limit);
    }
    if limits.control && !limits.access.admitted() {
        *remaining = remaining.checked_sub(len + 4).ok_or(Error::Limit)?;
    }
    limits.access.check()?;
    let mut frame = limits.frame(len)?;
    stream
        .read_exact(&mut frame.data)
        .await
        .map_err(|_| Error::Malformed)?;
    limits.access.check()?;
    Ok(frame)
}

async fn read_loop(mut stream: RecvStream, limits: &Limits, mut rx: mpsc::Receiver<ReadRequest>) {
    let mut remaining = WINDOW as usize;
    while let Some((max, network, mut reply)) = rx.recv().await {
        // Waiting for local review or a quiet admitted peer is not a
        // partial frame. The session still owns the negotiation deadline.
        let mut header = [0; 4];
        tokio::select! {
            biased;
            _ = reply.closed() => break,
            result = stream.read_exact(&mut header[..1]) => {
                if result.is_err() {
                    let _ = reply.send(Err(Error::Offline));
                    break;
                }
            }
        }
        let generation = network.map(|rx| rx.borrow().clone());
        let result = tokio::select! {
            biased;
            _ = reply.closed() => break,
            r = timeout(FRAME_TIME, receive(&mut stream, limits, &mut remaining, max, header)) =>
                r.unwrap_or(Err(Error::Timeout)),
        };
        let failed = result.is_err();
        if reply.send(result.map(|frame| (frame, generation))).is_err() || failed {
            break;
        }
    }
    let _ = stream.stop(RESET.into());
}

pub(super) async fn serve(
    (tx, rx): (SendStream, RecvStream),
    priority: i32,
    limits: Limits,
    reply: oneshot::Sender<Result<Stream>>,
) {
    let writer = NativeWriter {
        stream: tx,
        finished: false,
    };
    if writer.stream.set_priority(priority).is_err() {
        return;
    }
    let (write, writes) = mpsc::channel(1);
    let (read, reads) = mpsc::channel(1);
    let handle = Stream {
        writer: Writer {
            limits: limits.clone(),
            tx: write,
            #[cfg(feature = "test-loopback")]
            reset_after_prefix: None,
        },
        reader: Reader {
            access: limits.access.clone(),
            tx: read,
        },
    };
    if reply.send(Ok(handle)).is_err() {
        return;
    }
    tokio::join!(
        writer.serve(limits.clone(), writes),
        read_loop(rx, &limits, reads)
    );
}
