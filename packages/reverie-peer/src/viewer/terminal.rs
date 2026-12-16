//! Frames travel independently of viewer activity. Only explicit application
//! of a full frame enables input. No transport heartbeat renews a lease.
use super::driver::ViewerSession;
use crate::{
    Run,
    link::{self, Attachment, History, Instruction, Operation},
};
use device_link::{Delivery, Error, Frame, Kind, Link, ReceiveHalf, SendHalf};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::timeout,
};
use uuid::Uuid;

#[derive(Default)]
struct Grid {
    full: Option<u32>,
    applied: Option<u32>,
    resizing: Option<u32>,
    closed: bool,
}

#[derive(Clone)]
pub struct HistoryClient {
    link: Arc<Link>,
    attachment: Attachment,
    epoch: watch::Receiver<u64>,
    grid: Arc<Mutex<Grid>>,
}

type Write = (Vec<u8>, oneshot::Sender<Result<(), Delivery>>);

// Own the sending half outside the UI task so suspension drops the stream
// even when the WebView cannot issue a release or poll another frame.
async fn send_input(
    mut writer: SendHalf,
    mut pending: mpsc::Receiver<Write>,
    mut epoch: watch::Receiver<u64>,
    context: device_link::LinkContext,
) {
    let work = async move {
        while let Some((bytes, ack)) = pending.recv().await {
            if ack.is_closed() {
                return;
            }
            let result = writer.write(&bytes).await;
            if ack.send(result).is_err() || result.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        biased;
        _=epoch.changed()=>{},
        _=context.closed()=>{},
        _=work=>{},
    }
}

pub struct Input {
    writer: mpsc::Sender<Write>,
    state: HistoryClient,
    next: u64,
}
// The streams are independent. Until the owner answers A or closes its
// stream, an attach B on the same run could reach the owner before A.
type Opening = tokio::sync::Mutex<bool>;

#[derive(Default)]
pub(super) struct Openings(Mutex<Vec<(Run, Arc<Opening>)>>);
impl Openings {
    fn for_run(&self, run: Run) -> Result<Arc<Opening>, Error> {
        let mut entries = self.0.lock().unwrap();
        entries.retain(|(_, entry)| {
            Arc::strong_count(entry) > 1 || entry.try_lock().is_ok_and(|blocked| *blocked)
        });
        if let Some((_, entry)) = entries.iter().find(|(key, _)| *key == run) {
            return Ok(entry.clone());
        }
        if entries.len() >= 8 {
            return Err(Error::Limit);
        }
        let entry = Arc::new(Opening::new(false));
        entries.push((run, entry.clone()));
        Ok(entry)
    }
}

enum Reader {
    First(tokio::task::JoinHandle<Result<(ReceiveHalf, Frame), Error>>),
    Live(ReceiveHalf),
}

impl Reader {
    async fn read(&mut self) -> Result<Frame, Error> {
        match self {
            Self::First(task) => {
                let (reader, frame) = task.await.map_err(|_| Error::Offline)??;
                *self = Self::Live(reader);
                Ok(frame)
            }
            Self::Live(reader) => reader.read(link::HISTORY_BYTES).await,
        }
    }
}

pub struct Frames {
    reader: Reader,
    state: HistoryClient,
}

impl ViewerSession {
    /// Capture the current activity epoch before handing work to a runtime.
    /// Suspending between submission and the first poll cancels this attach.
    pub fn attach(
        &self,
        run: Run,
        cols: u16,
        rows: u16,
    ) -> impl Future<Output = Result<(Input, Frames), Error>> + Send + 'static {
        self.open_terminal(run, cols, rows, false)
    }

    pub fn open_terminal(
        &self,
        run: Run,
        cols: u16,
        rows: u16,
        take_control: bool,
    ) -> impl Future<Output = Result<(Input, Frames), Error>> + Send + 'static {
        let opening = self.openings.for_run(run);
        let state = HistoryClient {
            link: self.link.clone(),
            attachment: Attachment {
                owner: self.owner,
                connection: self.connection,
                run,
                id: Uuid::new_v4(),
            },
            epoch: self.activity(),
            grid: Arc::default(),
        };
        async move {
            let bytes = Instruction {
                attachment: state.attachment,
                sequence: 0,
                generation: 0,
                op: if take_control {
                    Operation::TakeControl { cols, rows }
                } else {
                    Operation::Attach { cols, rows }
                },
            }
            .encode("")
            .map_err(|_| Error::Policy)?;
            let opening = opening?;
            let mut epoch = state.epoch.clone();
            let context = state.link.context();
            let mut guard = tokio::select! {
                biased;
                _ = epoch.changed() => return Err(Error::Retired),
                _ = context.closed() => return Err(Error::Retired),
                result = timeout(Duration::from_secs(6), opening.lock_owned()) =>
                    result.map_err(|_| Error::Timeout)?,
            };
            if *guard {
                return Err(Error::Retired);
            }
            let stream = state.link.open(Kind::Terminal).await?;
            state.live()?;
            let (mut output, mut reader) = stream.split();
            // Install the reader before sending. Even cancellation of the write
            // or an unpolled WebView must preserve ordering until the owner replies.
            let reader = Reader::First(tokio::spawn(async move {
                let frame = match timeout(Duration::from_secs(16), reader.read(link::HISTORY_BYTES))
                    .await
                {
                    Ok(result) => result?,
                    Err(_) => {
                        // A local timeout cannot prove that the owner has seen
                        // this attach. Require a new connection for this run.
                        *guard = true;
                        return Err(Error::Timeout);
                    }
                };
                if frame.bytes() == link::CONTROL_IN_USE {
                    return Err(Error::Refused);
                }
                Ok((reader, frame))
            }));
            output.write(&bytes).await.map_err(|_| Error::Offline)?;
            let (writer, pending) = mpsc::channel(1);
            tokio::spawn(send_input(
                output,
                pending,
                state.epoch.clone(),
                state.link.context(),
            ));
            Ok((
                Input {
                    writer,
                    state: state.clone(),
                    next: 1,
                },
                Frames { reader, state },
            ))
        }
    }
}

impl HistoryClient {
    fn live(&self) -> Result<(), Error> {
        if self.epoch.has_changed().unwrap_or(true) || self.grid.lock().unwrap().closed {
            return Err(Error::Retired);
        }
        self.link.context().try_reserve(|| ())
    }
    pub async fn rows(&self, start: u64, count: u32) -> Result<Frame, Error> {
        self.live()?;
        let generation = self.grid.lock().unwrap().applied.ok_or(Error::Policy)?;
        self.rows_for(generation, start, count).await
    }

    pub async fn rows_for(&self, generation: u32, start: u64, count: u32) -> Result<Frame, Error> {
        self.live()?;
        if self.grid.lock().unwrap().applied != Some(generation) {
            return Err(Error::Retired);
        }
        let request = History {
            attachment: self.attachment,
            request: Uuid::new_v4(),
            generation,
            start,
            count,
        };
        let bytes = request.encode().map_err(|_| Error::Policy)?;
        let frame = timeout(Duration::from_secs(6), async {
            let mut stream = self.link.open(Kind::History).await?;
            stream.write(&bytes).await.map_err(|_| Error::Offline)?;
            let header = stream.read(link::HEADER_BYTES).await?;
            if History::decode(header.bytes()).map_err(|_| Error::Protocol)? != request {
                return Err(Error::Protocol);
            }
            stream.read(link::HISTORY_BYTES).await
        })
        .await
        .map_err(|_| Error::Timeout)??;
        request
            .validate_band(frame.bytes())
            .map_err(|_| Error::Protocol)?;
        self.live()?;
        let grid = self.grid.lock().unwrap();
        if grid.closed || grid.applied != Some(generation) {
            return Err(Error::Retired);
        }
        Ok(frame)
    }
}

impl Input {
    pub fn history(&self) -> HistoryClient {
        self.state.clone()
    }

    pub async fn send(&mut self, op: Operation, text: &str) -> Result<(), Delivery> {
        use Operation::*;
        self.state.live().map_err(Delivery::Unsent)?;
        let generation = {
            let grid = self.state.grid.lock().unwrap();
            match op {
                Attach { .. } | TakeControl { .. } | Applied => {
                    return Err(Delivery::Unsent(Error::Policy));
                }
                Release | Renew => grid.applied.unwrap_or_default(),
                _ => grid.applied.ok_or(Delivery::Unsent(Error::Policy))?,
            }
        };
        self.write(op, text, generation).await
    }

    /// Called only after the renderer acknowledges a full frame.
    pub async fn applied(&mut self, generation: u32) -> Result<(), Delivery> {
        self.state.live().map_err(Delivery::Unsent)?;
        if self.state.grid.lock().unwrap().full != Some(generation) {
            return Err(Delivery::Unsent(Error::Policy));
        }
        self.write(Operation::Applied, "", generation).await?;
        let mut grid = self.state.grid.lock().unwrap();
        if grid.full == Some(generation) {
            grid.applied = Some(generation);
        }
        Ok(())
    }

    async fn write(&mut self, op: Operation, text: &str, generation: u32) -> Result<(), Delivery> {
        let bytes = Instruction {
            attachment: self.state.attachment,
            sequence: self.next,
            generation,
            op,
        }
        .encode(text)
        .map_err(|_| Delivery::Unsent(Error::Limit))?;
        self.next += 1;
        if matches!(op, Operation::Resize { .. }) {
            let mut grid = self.state.grid.lock().unwrap();
            grid.resizing = Some(generation);
            grid.full = None;
            grid.applied = None;
        }
        let (ack, done) = oneshot::channel();
        let result = if self.writer.try_send((bytes, ack)).is_ok() {
            done.await
                .unwrap_or(Err(Delivery::PossiblySent(Error::Retired)))
        } else {
            Err(Delivery::Unsent(Error::Retired))
        };
        if result.is_err() || op == Operation::Release {
            self.state.grid.lock().unwrap().closed = true;
        }
        result
    }
}

impl Frames {
    pub async fn next(&mut self) -> Result<Frame, Error> {
        let result = self.receive().await;
        if result.is_err() {
            self.state.grid.lock().unwrap().closed = true;
        }
        result
    }
    async fn receive(&mut self) -> Result<Frame, Error> {
        loop {
            self.state.live()?;
            let frame = tokio::select! {
                biased;
                _=self.state.epoch.changed()=>return Err(Error::Retired),
                result=self.reader.read()=>result?,
            };
            self.state.live()?;
            let (generation, full) =
                link::frame_header(frame.bytes()).map_err(|_| Error::Protocol)?;
            let mut grid = self.state.grid.lock().unwrap();
            if grid.resizing == Some(generation) {
                continue;
            }
            if full {
                if grid.full != Some(generation) {
                    grid.applied = None;
                }
                grid.full = Some(generation);
                grid.resizing = None;
            } else if grid.full != Some(generation) {
                continue;
            }
            return Ok(frame);
        }
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.state.grid.lock().unwrap().closed = true;
    }
}
impl Drop for Frames {
    fn drop(&mut self) {
        self.state.grid.lock().unwrap().closed = true;
    }
}
