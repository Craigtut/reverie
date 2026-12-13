//! Both endpoints can issue operations on the same SSH channel. One turn
//! per direction keeps large projections from colliding on bounded pipes.
use super::*;
use reverie_peer::{
    Workspace,
    wire::{Channel, MAX_ROWS, Pipe, Request, Update},
};
use std::thread;

impl Hub {
    fn project(&self, connection: Uuid) -> io::Result<Workspace> {
        let snapshot = self
            .repo
            .begin_write()
            .and_then(|_guard| self.repo.load_snapshot())
            .map_err(io::Error::other)?;
        let mut view = projection::project(self.identity.id, &snapshot);
        view.control = Some(self.controller.describe(connection, &snapshot));
        validate(&view, self.identity.id, connection)?;
        Ok(view)
    }

    pub fn serve<P: Pipe>(
        &self,
        mut channel: Channel<P>,
        id: Uuid,
        grant: Uuid,
        dialer: bool,
    ) -> io::Result<()> {
        let connection = channel.connection;
        {
            let mut state = self.state.lock().unwrap();
            let peer = state
                .peers
                .get_mut(&id)
                .ok_or(io::ErrorKind::NotConnected)?;
            if peer.record.grant != grant
                || peer.record.key != channel.remote_key
                || peer.active.is_some()
                || peer.record.route.is_some() != dialer
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            if let Some(bridge) = &self.bridge {
                bridge.agent_online(id, &peer.record.name, grant, connection);
            }
            peer.active = Some(connection);
            peer.dialing = false;
            peer.outbox.view.phase = Phase::Connecting;
            peer.outbox.view.error = None;
        }
        let result = self.exchange(&mut channel, id, grant, dialer);
        if let Some(bridge) = &self.bridge {
            bridge.agent_offline(id, connection);
        }
        let mut state = self.state.lock().unwrap();
        if let Some(p) = state
            .peers
            .get_mut(&id)
            .filter(|p| p.active == Some(connection))
        {
            p.lost(
                Phase::Offline,
                if dialer {
                    "Reconnecting automatically."
                } else {
                    "Waiting for the other computer."
                },
            );
        }
        result
    }

    fn exchange<P: Pipe>(
        &self,
        channel: &mut Channel<P>,
        id: Uuid,
        grant: Uuid,
        dialer: bool,
    ) -> io::Result<()> {
        let connection = channel.connection;
        let mut last = None;
        let mut receipt = None;
        let mut terminal_server = terminal::Server::default();
        let mut response = None;
        let mut binary = Vec::new();
        let mut interactive_until = Instant::now();
        let mut first = true;
        let mut projected = None;
        let mut force = true;
        loop {
            let turn = reverie_peer::Deadline::after(Duration::from_secs(15));
            if !first || dialer {
                let mut workspace = None;
                if force
                    || projected.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(3))
                {
                    let fresh = self.project(connection)?;
                    projected = Some(Instant::now());
                    if last.as_ref() != Some(&fresh) {
                        last = Some(fresh.clone());
                        workspace = Some(fresh);
                    }
                    force = false;
                }
                let (request, terminal) = {
                    let mut state = self.state.lock().unwrap();
                    if !state.active(id, connection) {
                        return Ok(());
                    }
                    let peer = state.peers.get_mut(&id).unwrap();
                    (peer.outbox.next(), peer.terminals.next())
                };
                if terminal.is_some() {
                    interactive_until = Instant::now() + Duration::from_secs(2);
                }
                channel.send(&Update {
                    agents: self
                        .bridge
                        .as_ref()
                        .and_then(|bridge| bridge.agent_exchange(id, connection)),
                    terminal,
                    reply: response.take(),
                    workspace,
                    request,
                    receipt: receipt.take(),
                })?;
                if !binary.is_empty() {
                    channel.send_bytes(&binary)?;
                    binary = Vec::new();
                }
            }
            let update: Update = channel.receive(8 * 1024 * 1024)?;
            let payload = if update.reply.as_ref().is_some_and(|r| r.binary) {
                channel.receive_bytes(reverie_peer::terminal::MAX_BINARY)?
            } else {
                Vec::new()
            };
            // A suspended owner can wake with an old approval or input already
            // in the pipe. Reconnect and reconcile receipts before executing more.
            if turn.expired() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if first && update.workspace.is_none() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            first = false;
            if let Some(view) = &update.workspace {
                validate(view, id, connection)?;
            }
            {
                let mut state = self.state.lock().unwrap();
                if !state.active(id, connection) {
                    return Ok(());
                }
                let peer = state.peers.get_mut(&id).unwrap();
                peer.failures = 0;
                peer.terminals.receive(update.reply, payload)?;
                if let Some(view) = update.workspace {
                    peer.outbox.connected(view)
                }
                if let Some(result) = update.receipt
                    && !peer.outbox.accept(result)
                {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            if let Some(bridge) = &self.bridge
                && let Some(agents) = update.agents
            {
                bridge.agent_receive(id, connection, agents)?;
            }
            if let Some(req) = update.terminal {
                if req.owner != self.identity.id || req.connection != connection {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let (reply, data) = terminal_server.execute(self.controller.as_ref(), req);
                response = Some(reply);
                binary = data;
            }
            let operation = match update.request {
                Request::Observe {} => None,
                Request::Command { request } => Some((
                    request.owner,
                    request.connection,
                    request.operation_id,
                    Some(request.action),
                )),
                Request::GetOperation {
                    owner,
                    connection,
                    operation_id,
                } => Some((owner, connection, operation_id, None)),
            };
            if let Some((owner, session, op, action)) = operation {
                if owner != self.identity.id || session != connection || op.is_nil() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let permit = Permit {
                    hub: self,
                    connection,
                    viewer: id,
                    grant,
                };
                receipt = Some(self.controller.handle(permit, op, action));
                force = true;
            }
            let serving = terminal_server.active();
            if dialer && receipt.is_none() && response.is_none() {
                // The receiver can also initiate a terminal request. Keep
                // turns short during active viewing in either direction.
                let viewing = interactive_until > Instant::now();
                let (steps, delay) = if serving {
                    (1, 16)
                } else if viewing {
                    (8, 5)
                } else {
                    (10, 100)
                };
                for _ in 0..steps {
                    let ready = {
                        let state = self.state.lock().unwrap();
                        if !state.active(id, connection) {
                            return Ok(());
                        }
                        let peer = &state.peers[&id];
                        peer.outbox.ready(false) || peer.terminals.ready()
                    };
                    if ready || self.bridge.as_ref().is_some_and(|b| b.agent_ready(id)) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(delay))
                }
            }
        }
    }
}

fn validate(view: &Workspace, owner: Uuid, connection: Uuid) -> io::Result<()> {
    let control = view.control.as_ref().ok_or(io::ErrorKind::InvalidData)?;
    if view.machine_id != owner
        || control.connection != connection
        || view.projects.len()
            + view.topics.len()
            + view.sessions.len()
            + control.targets.len()
            + control.runs.len()
            + control.resumes.len()
            + control.unavailable.len()
            + control.approvals.len()
            > MAX_ROWS
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}
