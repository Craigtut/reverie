//! A lease lives only on its authenticated connection. The viewer pulls a
//! bounded batch, consumes it, then requests the next one. No input replay
//! queue survives a transport failure.
use super::*;
use reverie_peer::{Deadline, Run, terminal::*};
use std::{collections::VecDeque, sync::mpsc};

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalError {
    Offline,
    Interrupted,
    Unavailable,
    TooLarge,
    Invalid,
    Busy,
}
const IDLE: Duration = Duration::from_secs(6);

pub trait Terminal: Send {
    fn apply(&mut self, action: TerminalAction) -> anyhow::Result<Option<Vec<u8>>>;
    fn drain(&mut self) -> anyhow::Result<Vec<Vec<u8>>>;
}

type ResultBytes = Result<Vec<u8>, TerminalError>;
pub struct TerminalResponse(mpsc::Receiver<ResultBytes>);
impl TerminalResponse {
    pub fn wait(self) -> ResultBytes {
        self.0
            .recv_timeout(Duration::from_secs(8))
            .unwrap_or(Err(TerminalError::Offline))
    }
}

struct Ticket {
    request: TerminalRequest,
    expires: Deadline,
    reply: mpsc::Sender<ResultBytes>,
}
#[derive(Default)]
pub(super) struct Queue {
    pending: VecDeque<Ticket>,
    sent: Option<InFlight>,
    // Only identity and the next sequence. Never retain the previous input.
    release: Option<TerminalRequest>,
    suspended: bool,
}

struct InFlight {
    attachment: Uuid,
    sequence: u64,
    reply: Option<mpsc::Sender<ResultBytes>>,
}
impl Network {
    // The viewer can be suspended independently of its peer, incoming
    // terminal controller and MCP conversations.
    pub fn suspend_viewer(&self) {
        let mut state = self.0.state.lock().unwrap();
        for peer in state.peers.values_mut() {
            peer.outbox.suspend();
            peer.terminals.suspend();
        }
    }

    pub fn terminal(&self, request: TerminalRequest) -> Result<TerminalResponse, TerminalError> {
        if !request.valid() {
            return Err(TerminalError::Invalid);
        }
        let mut state = self.0.state.lock().unwrap();
        let peer = state
            .peers
            .get_mut(&request.owner)
            .filter(|p| {
                p.active == Some(request.connection) && p.outbox.view.phase == Phase::Online
            })
            .ok_or(TerminalError::Offline)?;
        if peer.terminals.pending.len() >= 4 {
            return Err(TerminalError::Busy);
        }
        let (reply, rx) = mpsc::channel();
        peer.terminals.pending.push_back(Ticket {
            request,
            expires: Deadline::after(Duration::from_secs(3)),
            reply,
        });
        Ok(TerminalResponse(rx))
    }
}

impl Queue {
    fn suspend(&mut self) {
        self.suspended = self.release.is_some();
        for ticket in self.pending.drain(..) {
            let _ = ticket.reply.send(Err(TerminalError::Interrupted));
        }
        // Consume the reply on the wire but never forward its pixels.
        if let Some(tx) = self.sent.as_mut().and_then(|sent| sent.reply.take()) {
            let _ = tx.send(Err(TerminalError::Interrupted));
        }
    }

    pub fn ready(&self) -> bool {
        self.suspended || !self.pending.is_empty()
    }
    pub fn next(&mut self) -> Option<TerminalRequest> {
        if std::mem::take(&mut self.suspended)
            && let Some(req) = self.release.take()
        {
            self.sent = Some(InFlight {
                attachment: req.attachment,
                sequence: req.sequence,
                reply: None,
            });
            return Some(req);
        }
        while let Some(ticket) = self.pending.pop_front() {
            if ticket.expires.expired() {
                let _ = ticket.reply.send(Err(TerminalError::Interrupted));
                continue;
            }
            let req = ticket.request;
            self.sent = Some(InFlight {
                attachment: req.attachment,
                sequence: req.sequence,
                reply: Some(ticket.reply),
            });
            // An old tab can finish closing after a new one has attached.
            if matches!(req.action, TerminalAction::Attach { .. })
                || self
                    .release
                    .as_ref()
                    .is_some_and(|r| r.attachment == req.attachment)
            {
                self.release =
                    (!matches!(req.action, TerminalAction::Release)).then_some(TerminalRequest {
                        owner: req.owner,
                        connection: req.connection,
                        run: req.run,
                        attachment: req.attachment,
                        sequence: req.sequence + 1,
                        action: TerminalAction::Release,
                    });
            }
            return Some(req);
        }
        None
    }
    pub fn receive(&mut self, reply: Option<TerminalReply>, bytes: Vec<u8>) -> io::Result<()> {
        match (self.sent.take(), reply) {
            (None, None) => Ok(()),
            (Some(sent), Some(r))
                if sent.attachment == r.attachment && sent.sequence == r.sequence =>
            {
                let result = match r.status {
                    TerminalStatus::Ok => Ok(bytes),
                    TerminalStatus::Unavailable => Err(TerminalError::Unavailable),
                    TerminalStatus::Interrupted => Err(TerminalError::Interrupted),
                    TerminalStatus::TooLarge => Err(TerminalError::TooLarge),
                };
                if let Some(tx) = sent.reply {
                    let _ = tx.send(result);
                }
                Ok(())
            }
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

struct Lease {
    attachment: Uuid,
    run: Run,
    next: u64,
    expires: Deadline,
    terminal: Box<dyn Terminal>,
}

#[derive(Default)]
pub(super) struct Server(Option<Lease>);
impl Server {
    pub fn active(&mut self) -> bool {
        if self.0.as_ref().is_some_and(|lease| lease.expires.expired()) {
            self.0 = None;
        }
        self.0.is_some()
    }

    pub fn execute(
        &mut self,
        controller: &dyn Controller,
        req: TerminalRequest,
    ) -> (TerminalReply, Vec<u8>) {
        let mut reply = TerminalReply {
            attachment: req.attachment,
            sequence: req.sequence,
            status: TerminalStatus::Ok,
            binary: false,
        };
        let data = match self.dispatch(controller, req) {
            Ok(bytes) => bytes,
            Err(status) => {
                if self
                    .0
                    .as_ref()
                    .is_some_and(|l| l.attachment == reply.attachment)
                {
                    self.0 = None;
                }
                reply.status = status;
                Vec::new()
            }
        };
        reply.binary = !data.is_empty();
        (reply, data)
    }

    fn dispatch(
        &mut self,
        controller: &dyn Controller,
        req: TerminalRequest,
    ) -> Result<Vec<u8>, TerminalStatus> {
        use TerminalStatus::{Interrupted, TooLarge, Unavailable};
        self.active();
        if !req.valid() {
            return Err(Interrupted);
        }
        if let TerminalAction::Attach { cols, rows } = req.action {
            // A viewer switching tabs releases only its own previous lease.
            self.0 = None;
            let terminal = controller.attach(req.run, cols, rows).ok_or(Unavailable)?;
            self.0 = Some(Lease {
                attachment: req.attachment,
                run: req.run,
                next: 0,
                expires: Deadline::after(IDLE),
                terminal,
            });
        }
        let lease = self
            .0
            .as_mut()
            .filter(|l| {
                l.attachment == req.attachment && l.run == req.run && l.next == req.sequence
            })
            .ok_or(Interrupted)?;
        lease.next += 1;
        lease.expires = Deadline::after(IDLE);
        let mut bytes = Vec::new();
        let mut append = |data: Vec<u8>| {
            if data.is_empty() || data.len() + 4 + bytes.len() > MAX_BINARY {
                return Err(TooLarge);
            }
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&data);
            Ok(())
        };
        match req.action {
            TerminalAction::Release => {
                self.0 = None;
                return Ok(bytes);
            }
            TerminalAction::Attach { .. } | TerminalAction::Poll => (),
            action => {
                if let Some(rows) = lease.terminal.apply(action).map_err(|_| Interrupted)? {
                    append(rows)?;
                }
            }
        }
        for frame in lease.terminal.drain().map_err(|_| Interrupted)? {
            append(frame)?;
        }
        Ok(bytes)
    }
}
