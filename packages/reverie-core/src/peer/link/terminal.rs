//! One attachment per terminal stream. The command reader and frame writer
//! run independently. Only the reader can renew authority.
use super::super::{Controller, Terminal};
use device_link::{Channel, Error, LinkContext, ReceiveHalf, SendHalf};
use reverie_peer::{
    Deadline,
    link::{self, Attachment, History, Instruction, Operation},
    terminal::TerminalAction,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    sync::{Notify, Semaphore, mpsc, watch},
    task::{JoinSet, spawn_blocking},
    time::timeout,
};
use uuid::Uuid;

const IDLE: Duration = Duration::from_secs(6);
// Detached blocking work keeps its permit across cancellation and reconnect.
static HOST_WORK: Semaphore = Semaphore::const_new(64);
static HISTORY_WORK: Semaphore = Semaphore::const_new(16);

pub type HostReply = Box<dyn FnOnce() -> Result<Option<Vec<u8>>, Error> + Send>;

/// A desktop view may end before the sender notices stream backpressure.
/// Reclaim and final queue insertion synchronize on this short lock.
#[derive(Clone)]
pub struct AttachmentLease {
    live: Arc<Mutex<bool>>,
    retired: Arc<Notify>,
}
impl AttachmentLease {
    pub fn retire(&self) {
        *self.live.lock().unwrap() = false;
        self.retired.notify_one();
    }
}

/// The controller prepares an attachment outside the gate. Only the host
/// writer insertion can claim the view, after the run has been checked.
pub struct Attach<'a> {
    pub run: reverie_peer::Run,
    pub cols: u16,
    pub rows: u16,
    pub take_control: bool,
    pub frames: Arc<Notify>,
    pub lease: AttachmentLease,
    pub permit: TerminalPermit<'a>,
}

/// Reserve space before taking the grant gate. The caller still holds the
/// host's view and run locks. A stalled preparation cannot extend a lease.
pub struct TerminalPermit<'a> {
    context: &'a LinkContext,
    live: &'a Mutex<bool>,
    deadline: &'a Deadline,
}
impl TerminalPermit<'_> {
    pub fn accept<T>(&self, sender: &mpsc::Sender<T>, batch: T) -> Result<(), Error> {
        let slot = sender.try_reserve().map_err(|_| Error::Deferred)?;
        let live = self.live.lock().unwrap();
        self.context.try_reserve(|| {
            if !*live || self.deadline.expired() {
                return Err(Error::Retired);
            }
            slot.send(batch);
            Ok(())
        })?
    }
}

#[derive(Default, Clone)]
pub(super) struct Screens(Arc<Mutex<HashMap<Uuid, Entry>>>);

struct Entry {
    run: reverie_peer::Run,
    lease: AttachmentLease,
    handoff: Arc<tokio::sync::Mutex<()>>,
    seat: Weak<Seat>,
}

struct Seat {
    attachment: Attachment,
    context: LinkContext,
    state: Mutex<State>,
    // All transitions run under the state lock. History observes them
    // independently so it never holds the terminal while waiting.
    grid: watch::Sender<Grid>,
    live: Arc<Mutex<bool>>,
    expires: tokio::sync::watch::Sender<tokio::time::Instant>,
    frames: Arc<Notify>,
    // Drop the host terminal before letting the next controller acquire it.
    _handoff: tokio::sync::OwnedMutexGuard<()>,
    _registration: Registration,
}

struct State {
    terminal: Box<dyn Terminal>,
    deadline: Deadline,
    next: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Grid {
    Empty,
    Sent(u32),
    Applied(u32),
}

impl Grid {
    fn generation(self) -> Option<u32> {
        match self {
            Self::Empty => None,
            Self::Sent(id) | Self::Applied(id) => Some(id),
        }
    }

    // A history request can overtake Applied on its independent stream.
    // Wait only for the exact full frame already sent to this attachment.
    async fn wait_applied(mut grid: watch::Receiver<Self>, generation: u32) -> Result<(), Error> {
        let observed = *timeout(
            IDLE,
            grid.wait_for(|state| *state != Self::Sent(generation)),
        )
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Retired)?;
        if observed != Self::Applied(generation) {
            return Err(Error::Retired);
        }
        Ok(())
    }
}

// Retire immediately on stream cancellation, even if a blocking worker
// still holds the host terminal and its registration.
struct Active(AttachmentLease);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.retire();
    }
}

struct Registration {
    screens: Screens,
    id: Uuid,
}
impl Drop for Registration {
    fn drop(&mut self) {
        self.screens.0.lock().unwrap().remove(&self.id);
    }
}

impl Seat {
    fn check(&self, state: &State) -> Result<(), Error> {
        if !*self.live.lock().unwrap() || state.deadline.expired() {
            return Err(Error::Retired);
        }
        Ok(())
    }

    fn command(
        &self,
        cmd: Instruction,
        text: String,
        received: Deadline,
    ) -> Result<Option<HostReply>, Error> {
        use Operation::*;
        let mut state = self.state.lock().unwrap();
        self.check(&state)?;
        if cmd.attachment != self.attachment || cmd.sequence != state.next {
            return Err(Error::Protocol);
        }
        state.next += 1;
        let mut reply = None;
        match cmd.op {
            Attach { .. } | TakeControl { .. } => return Err(Error::Protocol),
            Release => return Ok(None),
            Renew => {}
            Applied => {
                if self.grid.borrow().generation() != Some(cmd.generation) {
                    return Err(Error::Retired);
                }
                self.grid.send_replace(Grid::Applied(cmd.generation));
            }
            Input | Paste | Resize { .. } => {
                if *self.grid.borrow() != Grid::Applied(cmd.generation) {
                    return Err(Error::Retired);
                }
                let action = match cmd.op {
                    Input => TerminalAction::Input { input: text },
                    Paste => TerminalAction::Paste { text },
                    Resize { cols, rows } => {
                        self.grid.send_replace(Grid::Empty);
                        TerminalAction::Resize { cols, rows }
                    }
                    _ => unreachable!(),
                };
                // The adapter validates the actual host view and run under its
                // locks. Only the nonblocking insertion runs under the grant.
                let State {
                    terminal, deadline, ..
                } = &mut *state;
                reply = Some(terminal.link_accept(
                    cmd.generation,
                    action,
                    &TerminalPermit {
                        context: &self.context,
                        live: &self.live,
                        deadline,
                    },
                )?);
            }
        }
        state.deadline = received;
        Ok(reply)
    }

    async fn commands(
        self: Arc<Self>,
        mut input: ReceiveHalf,
        first: device_link::Frame,
    ) -> Result<(), Error> {
        let mut first = Some(first);
        let mut pending: JoinSet<Result<(), Error>> = JoinSet::new();
        loop {
            // Keep partially read instructions pinned while waiting for any
            // outstanding acknowledgements. Bound work per attachment.
            let mut read = std::pin::pin!(async {
                match first.take() {
                    Some(bytes) => Ok(bytes),
                    None => input.read(link::TERMINAL_BYTES).await,
                }
            });
            let bytes = loop {
                tokio::select! {
                    biased;
                    Some(status)=pending.join_next(),if !pending.is_empty()=>status.map_err(|_|Error::Offline)??,
                    bytes=&mut read,if pending.len()<4=>break bytes?,
                }
            };
            let until = tokio::time::Instant::now() + IDLE;
            let received = Deadline::after(IDLE);
            let (cmd, text) = Instruction::decode(bytes.bytes()).map_err(|_| Error::Protocol)?;
            let release = matches!(cmd.op, Operation::Release);
            let text = text.to_owned();
            let seat = self.clone();
            let slot = HOST_WORK.try_acquire().map_err(|_| Error::Limit)?;
            let reply = spawn_blocking(move || {
                let reply = seat.command(cmd, text, received)?;
                Ok::<_, Error>(reply.map(|wait| (slot, wait)))
            })
            .await
            .map_err(|_| Error::Offline)??;
            if release {
                return Ok(());
            }
            self.expires.send_replace(until);
            if let Some((slot, wait)) = reply {
                pending.spawn_blocking(move || {
                    let _slot = slot;
                    wait().map(|_| ())
                });
            }
        }
    }

    async fn expiry(&self) -> Result<(), Error> {
        loop {
            let until = *self.expires.borrow();
            tokio::time::sleep_until(until).await;
            if *self.expires.borrow() <= tokio::time::Instant::now() {
                return Err(Error::Timeout);
            }
        }
    }

    fn drain(&self) -> Result<Vec<Vec<u8>>, Error> {
        let mut state = self.state.lock().unwrap();
        self.check(&state)?;
        let batch = state.terminal.drain().map_err(|_| Error::Retired)?;
        if batch.len() > 64 {
            return Err(Error::Limit);
        }
        let mut remaining = link::HISTORY_BYTES;
        for bytes in &batch {
            remaining = remaining.checked_sub(bytes.len()).ok_or(Error::Limit)?;
            let (generation, full) = link::frame_header(bytes).map_err(|_| Error::Protocol)?;
            if self.grid.borrow().generation() != Some(generation) {
                if !full {
                    return Err(Error::Protocol);
                }
                self.grid.send_replace(Grid::Sent(generation));
            }
        }
        Ok(batch)
    }

    async fn push(self: Arc<Self>, mut output: SendHalf) -> Result<(), Error> {
        loop {
            self.frames.notified().await;
            let seat = self.clone();
            let slot = HOST_WORK.try_acquire().map_err(|_| Error::Limit)?;
            let batch = spawn_blocking(move || {
                let _slot = slot;
                seat.drain()
            })
            .await
            .map_err(|_| Error::Offline)??;
            for bytes in batch {
                output.write(&bytes).await.map_err(|_| Error::Offline)?;
            }
        }
    }

    fn rows(&self, request: History) -> Result<HostReply, Error> {
        let mut state = self.state.lock().unwrap();
        self.check(&state)?;
        if request.attachment != self.attachment
            || *self.grid.borrow() != Grid::Applied(request.generation)
        {
            return Err(Error::Retired);
        }
        let action = TerminalAction::History {
            start_id: request.start,
            count: request.count,
            generation: request.generation,
        };
        let State {
            terminal, deadline, ..
        } = &mut *state;
        let wait = terminal.link_accept(
            request.generation,
            action,
            &TerminalPermit {
                context: &self.context,
                live: &self.live,
                deadline,
            },
        )?;
        Ok(wait)
    }

    fn check_rows(&self, request: History, bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
        let state = self.state.lock().unwrap();
        self.check(&state)?;
        if *self.grid.borrow() != Grid::Applied(request.generation) {
            return Err(Error::Retired);
        }
        if bytes.len() > link::HISTORY_BYTES {
            return Err(Error::Limit);
        }
        request.validate_band(&bytes).map_err(|_| Error::Protocol)?;
        Ok(bytes)
    }
}

impl Screens {
    pub(super) async fn open(
        self,
        mut stream: Channel,
        owner: Uuid,
        context: LinkContext,
        controller: Arc<dyn Controller>,
    ) -> Result<(), Error> {
        let header = timeout(IDLE, stream.read(link::TERMINAL_BYTES))
            .await
            .map_err(|_| Error::Timeout)??;
        let (cmd, _) = Instruction::decode(header.bytes()).map_err(|_| Error::Protocol)?;
        let (cols, rows, take_control) = match cmd.op {
            Operation::Attach { cols, rows } => (cols, rows, false),
            Operation::TakeControl { cols, rows } => (cols, rows, true),
            _ => return Err(Error::Protocol),
        };
        let attachment = cmd.attachment;
        if attachment.owner != owner
            || attachment.connection.as_bytes() != context.connection().as_bytes()
        {
            return Err(Error::Direction);
        }
        let deadline = Deadline::after(IDLE);
        let until = tokio::time::Instant::now() + IDLE;
        let lease = AttachmentLease {
            live: Arc::new(Mutex::new(true)),
            retired: Arc::new(Notify::new()),
        };
        let handoff = {
            let mut entries = self.0.lock().unwrap();
            if entries.contains_key(&attachment.id) || entries.len() >= 8 {
                return Err(Error::Limit);
            }
            // Screens belongs to one connection. A new tab can replace its
            // own view of this run, never another run or another viewer.
            let mut handoff = None;
            for entry in entries.values().filter(|entry| entry.run == attachment.run) {
                entry.lease.retire();
                handoff = Some(entry.handoff.clone());
            }
            let handoff = handoff.unwrap_or_default();
            entries.insert(
                attachment.id,
                Entry {
                    run: attachment.run,
                    lease: lease.clone(),
                    handoff: handoff.clone(),
                    seat: Weak::new(),
                },
            );
            handoff
        };
        let _active = Active(lease.clone());
        let registration = Registration {
            screens: self.clone(),
            id: attachment.id,
        };
        let retired = lease.retired.clone();
        let live = lease.live.clone();
        let mut setup = Box::pin(async move {
            let guard = handoff.lock_owned().await;
            let slot = HOST_WORK.try_acquire().map_err(|_| Error::Limit)?;
            spawn_blocking(move || {
                let _slot = slot;
                let frames = Arc::new(Notify::new());
                let terminal = controller.link_attach(Attach {
                    run: attachment.run,
                    cols,
                    rows,
                    take_control,
                    frames: frames.clone(),
                    lease,
                    permit: TerminalPermit {
                        context: &context,
                        live: &live,
                        deadline: &deadline,
                    },
                })?;
                let state = State {
                    terminal,
                    deadline,
                    next: 1,
                };
                Ok::<_, Error>(Arc::new(Seat {
                    attachment,
                    context,
                    expires: tokio::sync::watch::channel(until).0,
                    state: Mutex::new(state),
                    grid: watch::channel(Grid::Empty).0,
                    frames,
                    live,
                    _handoff: guard,
                    _registration: registration,
                }))
            })
            .await
            .map_err(|_| Error::Offline)?
        });
        // Keep observing reset/release while the snapshot or lifecycle lock
        // is delayed. A partial frame must continue on the same read future.
        async fn next(mut input: ReceiveHalf) -> Result<(ReceiveHalf, device_link::Frame), Error> {
            let frame = input.read(link::TERMINAL_BYTES).await?;
            Ok((input, frame))
        }
        let (mut output, input) = stream.split();
        let mut incoming = Box::pin(next(input));
        let mut sequence = 1;
        let seat = loop {
            tokio::select! {
                biased;
                _=retired.notified()=>return Err(Error::Retired),
                _=tokio::time::sleep_until(until)=>return Err(Error::Timeout),
                result=&mut incoming=>{
                    let (input,bytes)=result?;
                    let (cmd,_)=Instruction::decode(bytes.bytes()).map_err(|_|Error::Protocol)?;
                    if cmd.attachment!=attachment || cmd.sequence!=sequence{return Err(Error::Protocol);}
                    match cmd.op {
                        Operation::Release=>return Ok(()),
                        Operation::Renew=>sequence+=1,
                        _=>return Err(Error::Protocol),
                    }
                    incoming=Box::pin(next(input));
                }
                result=&mut setup=>match result {
                    Err(Error::Refused) => {
                        output.write(link::CONTROL_IN_USE).await.map_err(|_| Error::Offline)?;
                        return output.finish().await.map_err(|_| Error::Offline);
                    }
                    other => break other?,
                },
            }
        };
        seat.state.lock().unwrap().next = sequence;
        self.0.lock().unwrap().get_mut(&attachment.id).unwrap().seat = Arc::downgrade(&seat);
        seat.frames.notify_one();
        tokio::select! {
            _=retired.notified()=>Err(Error::Retired),
            result=seat.clone().push(output)=>result,
            result=async{
                let (input,first)=incoming.await?;
                seat.clone().commands(input,first).await
            }=>result,
            result=seat.expiry()=>result,
        }
    }

    pub(super) async fn history(self, mut channel: Channel) -> Result<(), Error> {
        let frame = timeout(IDLE, channel.read(link::HEADER_BYTES))
            .await
            .map_err(|_| Error::Timeout)??;
        let request = History::decode(frame.bytes()).map_err(|_| Error::Protocol)?;
        let seat = self
            .0
            .lock()
            .unwrap()
            .get(&request.attachment.id)
            .and_then(|entry| entry.seat.upgrade())
            .ok_or(Error::Retired)?;
        if request.attachment != seat.attachment {
            return Err(Error::Retired);
        }
        let weak = Arc::downgrade(&seat);
        let grid = seat.grid.subscribe();
        drop(seat);
        Grid::wait_applied(grid, request.generation).await?;
        let seat = weak.upgrade().ok_or(Error::Retired)?;
        let slot = HISTORY_WORK.try_acquire().map_err(|_| Error::Limit)?;
        let bytes = spawn_blocking(move || {
            let _slot = slot;
            let wait = seat.rows(request)?;
            drop(seat);
            let bytes = wait()?.ok_or(Error::Protocol)?;
            weak.upgrade()
                .ok_or(Error::Retired)?
                .check_rows(request, bytes)
        })
        .await
        .map_err(|_| Error::Offline)??;
        channel
            .write(frame.bytes())
            .await
            .map_err(|_| Error::Offline)?;
        channel.write(&bytes).await.map_err(|_| Error::Offline)?;
        channel.finish().await.map_err(|_| Error::Offline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn i10_i11_history_can_arrive_before_the_display_acknowledgement() {
        for next in [
            Some(Grid::Applied(2)),
            Some(Grid::Empty),
            Some(Grid::Sent(3)),
            None,
        ] {
            let (screen, observed) = watch::channel(Grid::Sent(2));
            let mut read = std::pin::pin!(Grid::wait_applied(observed, 2));
            tokio::select! {
                biased;
                _ = &mut read => panic!("history completed before its display acknowledgement"),
                _ = std::future::ready(()) => {}
            }
            if let Some(next) = next {
                screen.send_replace(next);
            }
            drop(screen);
            let expected = if next == Some(Grid::Applied(2)) {
                Ok(())
            } else {
                Err(Error::Retired)
            };
            assert_eq!(read.await, expected);
        }
        let (_screen, observed) = watch::channel(Grid::Sent(3));
        assert_eq!(Grid::wait_applied(observed, 2).await, Err(Error::Retired));
    }
}
