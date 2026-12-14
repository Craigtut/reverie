//! One ordered delivery at a time in each direction. Keep the acknowledged
//! prefix across reconnects, and discard all routes on a new runtime epoch.
use super::*;
use std::io;

struct Outgoing {
    route: Uuid,
    event: Event,
    confirm: Option<(mpsc::Sender<MessageId>, MessageId)>,
}

pub(super) struct Delivery {
    epoch: Uuid,
    remote: Option<Uuid>,
    pub ready: bool,
    pub advertise: bool,
    received: u64,
    reply_stored: bool,
    acknowledged: u64,
    outstanding: bool,
    queue: VecDeque<Outgoing>,
}

impl Delivery {
    fn new() -> Self {
        Self {
            epoch: Uuid::new_v4(),
            remote: None,
            ready: false,
            advertise: true,
            received: 0,
            reply_stored: false,
            acknowledged: 0,
            outstanding: false,
            queue: VecDeque::new(),
        }
    }
    pub fn available(&self) -> bool {
        self.queue.len() < MAX_PENDING
    }
    pub fn push(
        &mut self,
        route: Uuid,
        event: Event,
        confirm: Option<(mpsc::Sender<MessageId>, MessageId)>,
    ) {
        self.queue.push_back(Outgoing {
            route,
            event,
            confirm,
        })
    }
    pub fn cancel(&mut self, id: Uuid) {
        for entry in self.queue.iter_mut().filter(|entry| entry.route == id) {
            entry.confirm = None;
            entry.event = match entry.event {
                Event::Decision { offer, .. } => Event::Decision {
                    offer,
                    accepted: None,
                },
                _ => Event::Cancelled,
            };
        }
    }
    fn acknowledge(&mut self, received: u64, reply_stored: bool) -> Result<()> {
        if received <= self.acknowledged {
            return Ok(());
        }
        ensure!(
            self.outstanding && received == self.acknowledged + 1,
            "Invalid acknowledgement"
        );
        let entry = self
            .queue
            .pop_front()
            .context("Unexpected acknowledgement")?;
        self.acknowledged = received;
        self.outstanding = false;
        if reply_stored && let Some((tx, id)) = entry.confirm {
            let _ = tx.send(id);
        }
        Ok(())
    }
}

fn label(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect()
}

impl Device {
    fn directory(&mut self, svc: &ConnectionService, rows: Vec<Registration>) -> Result<()> {
        ensure!(rows.len() <= 1024, "Oversized directory");
        let mut next = HashMap::new();
        for row in rows {
            ensure!(
                !row.token.is_nil() && !next.contains_key(&row.token),
                "Invalid registration"
            );
            let agent_kind = match row.agent.as_str() {
                "codex_cli" => AgentKind::CodexCli,
                "claude_code" => AgentKind::ClaudeCode,
                "cortex_code" => AgentKind::CortexCode,
                _ => continue,
            };
            let alias = self
                .contacts
                .get(&row.token)
                .map_or_else(Uuid::new_v4, |c| c.alias);
            let address = SessionAddress {
                agent_kind,
                project_id: None,
                project_name: row.project.as_deref().map(label),
                focus_id: Uuid::nil(),
                focus_title: label(&row.topic),
                session_title: label(&row.title),
            };
            next.insert(row.token, Contact { alias, address });
        }
        self.retire(svc, |c| !next.values().any(|p| p.alias == c.remote));
        self.contacts = next;
        Ok(())
    }

    fn ingest(
        &mut self,
        svc: &ConnectionService,
        local: &HashMap<SessionId, Local>,
        msg: Exchange,
    ) -> Result<()> {
        ensure!(!msg.epoch.is_nil(), "Invalid runtime");
        if !self.delivery.ready {
            ensure!(msg.directory.is_some(), "Missing directory");
            if self.delivery.remote.is_some_and(|id| id != msg.epoch) {
                self.retire(svc, |_| true);
                self.contacts.clear();
                let epoch = self.delivery.epoch;
                self.delivery = Delivery::new();
                self.delivery.epoch = epoch;
            }
            self.delivery.remote = Some(msg.epoch);
        }
        ensure!(self.delivery.remote == Some(msg.epoch), "Runtime changed");
        if let Some(rows) = msg.directory {
            self.directory(svc, rows)?;
        }
        if !self.delivery.ready {
            self.delivery.ready = true;
            svc.notify(ConnectionEvent::RequestsChanged);
        }
        if msg.receiver != Some(self.delivery.epoch) {
            ensure!(msg.next.is_none(), "Unbound delivery");
            return Ok(());
        }
        self.delivery.acknowledge(msg.received, msg.reply_stored)?;
        if let Some((index, event)) = msg.next
            && index > self.delivery.received
        {
            ensure!(index == self.delivery.received + 1, "Delivery gap");
            self.delivery.reply_stored = self.apply(svc, local, event)?;
            self.delivery.received = index;
        }
        Ok(())
    }
}

impl ConnectionService {
    #[cfg(test)]
    pub(crate) fn agent_online(&self, id: Uuid, name: &str, grant: Uuid, link: Uuid) {
        self.register_route(id, name, grant, link, || true);
    }

    pub(crate) fn agent_link_online(
        &self,
        id: Uuid,
        name: &str,
        context: &device_link::LinkContext,
    ) -> bool {
        self.register_route(
            id,
            name,
            Uuid::from_bytes(*context.pairing().as_bytes()),
            Uuid::from_bytes(*context.connection().as_bytes()),
            || context.try_reserve(|| ()).is_ok(),
        )
    }

    fn register_route(
        &self,
        id: Uuid,
        name: &str,
        grant: Uuid,
        link: Uuid,
        live: impl FnOnce() -> bool,
    ) -> bool {
        let mut routes = self.paired.lock().unwrap();
        // A delayed registration cannot pass this check after its successor
        // has published. Never hold the grant gate while allocating a route.
        if !live() {
            return false;
        }
        let device = routes.devices.entry(id).or_insert_with(|| Device {
            name: name.into(),
            grant,
            link: None,
            contacts: HashMap::new(),
            conversations: HashMap::new(),
            delivery: Delivery::new(),
        });
        if device.grant != grant {
            return false;
        }
        device.link = Some(link);
        device.delivery.ready = false;
        device.delivery.advertise = true;
        true
    }
    pub(crate) fn agent_offline(&self, id: Uuid, link: Uuid) {
        if let Some(device) = self.paired.lock().unwrap().devices.get_mut(&id)
            && device.link == Some(link)
        {
            device.link = None;
            self.notify(ConnectionEvent::RequestsChanged);
        }
    }
    pub(crate) fn agent_retire_grant(&self, id: Uuid, grant: Uuid) {
        let mut routes = self.paired.lock().unwrap();
        if routes.devices.get(&id).is_some_and(|d| d.grant == grant)
            && let Some(mut device) = routes.devices.remove(&id)
        {
            device.retire(self, |_| true);
        }
    }

    pub(crate) fn agent_exchange(&self, id: Uuid, link: Uuid) -> Option<Exchange> {
        let mut routes = self.paired.lock().unwrap();
        let Routes { local, devices } = &mut *routes;
        let device = devices.get_mut(&id).filter(|d| d.link == Some(link))?;
        let d = &mut device.delivery;
        let directory = std::mem::take(&mut d.advertise).then(|| {
            local
                .values()
                .take(1024)
                .map(|l| Registration {
                    token: l.token,
                    agent: l.address.agent_kind.as_str().into(),
                    project: l.address.project_name.as_deref().map(label),
                    topic: label(&l.address.focus_title),
                    title: label(&l.address.session_title),
                })
                .collect()
        });
        let next = if d.ready {
            d.queue
                .front()
                .map(|item| (d.acknowledged + 1, item.event.clone()))
        } else {
            None
        };
        d.outstanding |= next.is_some();
        Some(Exchange {
            epoch: d.epoch,
            receiver: d.ready.then_some(d.remote).flatten(),
            directory,
            received: d.received,
            reply_stored: d.reply_stored,
            next,
        })
    }
    pub(crate) fn agent_receive(&self, id: Uuid, link: Uuid, msg: Exchange) -> io::Result<()> {
        let mut routes = self.paired.lock().unwrap();
        let Routes { local, devices } = &mut *routes;
        let device = devices
            .get_mut(&id)
            .filter(|d| d.link == Some(link))
            .ok_or(io::ErrorKind::NotConnected)?;
        device
            .ingest(self, local, msg)
            .map_err(|_| io::ErrorKind::InvalidData.into())
    }
}
