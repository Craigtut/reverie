//! Machine-scoped routes for the existing connection service. Each desktop
//! stores its own connection, participant aliases and transcript. Only live
//! registrations can route. Persistent records confer no authority.
use super::*;
use crate::{
    bridge_server::{Clock, SystemClock},
    connection::RemoteAddress,
};
use anyhow::{Context, ensure};
use reverie_peer::agents::{Event, Exchange, Registration};
use std::{collections::VecDeque, sync::mpsc};
use uuid::Uuid;
mod conversation;
mod exchange;
use conversation::Conversation;

const MAX_PENDING: usize = 64;
const MAX_BODY: usize = 32 * 1024;
const MAX_REASON: usize = 2048;

struct Contact {
    alias: Uuid,
    address: SessionAddress,
}

struct Local {
    token: Uuid,
    address: SessionAddress,
}

#[derive(Default)]
pub(super) struct Routes {
    local: HashMap<SessionId, Local>,
    devices: HashMap<Uuid, Device>,
}

struct Device {
    name: String,
    grant: Uuid,
    link: Option<Uuid>,
    contacts: HashMap<Uuid, Contact>,
    conversations: HashMap<ConnectionId, Conversation>,
    delivery: exchange::Delivery,
}

impl Device {
    fn online(&self) -> bool {
        self.link.is_some() && self.delivery.ready
    }

    fn retire(&mut self, svc: &ConnectionService, matches: impl Fn(&Conversation) -> bool) {
        self.conversations.retain(|_, chat| {
            if !matches(chat) {
                return true;
            }
            self.delivery.cancel(chat.record.id);
            chat.retire(svc);
            false
        });
    }
}

impl Routes {
    pub(super) fn expire_outgoing(&mut self, svc: &ConnectionService, now: &str) {
        for device in self.devices.values_mut() {
            device.retire(svc, |chat| {
                !chat.owner
                    && chat
                        .record
                        .pending_request
                        .as_ref()
                        .is_some_and(|r| policy::expired(&r.expires_at, now))
            });
        }
    }

    pub(super) fn register(
        &mut self,
        svc: &ConnectionService,
        session: &RegisteredSession,
        same: bool,
    ) {
        if !same {
            self.unregister(svc, session.session_id);
        }
        let entry = self
            .local
            .entry(session.session_id)
            .or_insert_with(|| Local {
                token: Uuid::new_v4(),
                address: session.address.clone(),
            });
        entry.address = session.address.clone();
        for device in self.devices.values_mut() {
            device.delivery.advertise = true;
        }
    }

    pub(super) fn unregister(&mut self, svc: &ConnectionService, session: SessionId) {
        if self.local.remove(&session).is_none() {
            return;
        }
        for device in self.devices.values_mut() {
            device.retire(svc, |chat| chat.local == session);
            device.delivery.advertise = true;
        }
    }

    pub(super) fn peers(&self, caller: SessionId) -> Vec<PeerView> {
        let mut peers = Vec::new();
        for device in self.devices.values().filter(|d| d.online()) {
            for contact in device.contacts.values() {
                let open = device
                    .conversations
                    .values()
                    .find(|c| c.local == caller && c.remote == contact.alias && c.record.is_open());
                peers.push(PeerView {
                    session_id: contact.alias,
                    address: contact.address.clone(),
                    device_name: Some(device.name.clone()),
                    current_activity: None,
                    current_summary: None,
                    open_connection_id: open.map(|c| c.record.id),
                });
            }
        }
        peers.sort_by(|a, b| {
            (&a.device_name, &a.address.session_title)
                .cmp(&(&b.device_name, &b.address.session_title))
        });
        peers
    }

    pub(super) fn request(
        &mut self,
        svc: &ConnectionService,
        caller: SessionId,
        target: SessionId,
        reason: &str,
        now: &str,
        expires: &str,
    ) -> Result<Option<RequestOutcome>> {
        let Some((device, token)) = self.devices.values_mut().find_map(|d| {
            let token = d
                .contacts
                .iter()
                .find(|(_, c)| c.alias == target)
                .map(|(k, _)| *k)?;
            Some((d, token))
        }) else {
            return Ok(None);
        };
        ensure!(device.online(), "Paired computer is offline");
        let local = self
            .local
            .get(&caller)
            .ok_or_else(|| anyhow!("Session is not registered"))?;
        if let Some(chat) = device
            .conversations
            .values()
            .find(|c| c.local == caller && c.remote == target)
        {
            let connection_id = chat.record.id;
            if chat.record.is_open() {
                return Ok(Some(RequestOutcome::AlreadyOpen { connection_id }));
            }
            ensure!(!chat.owner, "Review the incoming connection request first");
            return Ok(Some(RequestOutcome::Pending {
                connection_id,
                request_id: chat.offer,
            }));
        }
        ensure!(
            device.delivery.available() && device.conversations.len() < MAX_PENDING,
            "Too many active requests"
        );
        let contact = &device.contacts[&token];
        let offer = Uuid::new_v4();
        let chat = Conversation::requested(
            svc,
            local,
            caller,
            &device.name,
            contact,
            offer,
            false,
            reason,
            now,
            expires,
        )?;
        let connection_id = chat.record.id;
        device.conversations.insert(connection_id, chat);
        device.delivery.push(
            connection_id,
            Event::Invite {
                from: local.token,
                to: token,
                offer,
                reason: reason.into(),
                expires: expires.into(),
            },
            None,
        );
        Ok(Some(RequestOutcome::Pending {
            connection_id,
            request_id: offer,
        }))
    }

    pub(super) fn active(&self, id: ConnectionId) -> bool {
        self.devices
            .values()
            .any(|d| d.conversations.contains_key(&id))
    }

    pub(super) fn recipient(&self, id: ConnectionId, caller: SessionId) -> bool {
        self.devices.values().any(|d| {
            d.conversations
                .get(&id)
                .is_some_and(|chat| chat.local == caller && chat.record.is_open())
        })
    }

    pub(super) fn approvable(&self, id: ConnectionId) -> bool {
        self.devices
            .values()
            .any(|d| d.online() && d.conversations.get(&id).is_some_and(|chat| chat.owner))
    }

    fn device(&mut self, id: ConnectionId) -> Result<&mut Device> {
        self.devices
            .values_mut()
            .find(|d| d.conversations.contains_key(&id))
            .ok_or_else(|| anyhow!("Paired session is no longer available"))
    }

    pub(super) fn decide(
        &mut self,
        svc: &ConnectionService,
        id: ConnectionId,
        accept: bool,
        now: &str,
        reason: Option<String>,
    ) -> Result<()> {
        let device = self.device(id)?;
        ensure!(
            device.online() && device.delivery.available(),
            "Paired computer is unavailable"
        );
        let chat = device.conversations.get_mut(&id).unwrap();
        ensure!(chat.owner, "Only the destination can approve this request");
        let channel = accept.then(Uuid::new_v4);
        chat.decide(svc, channel, now, reason)?;
        device.delivery.push(
            id,
            Event::Decision {
                offer: chat.offer,
                accepted: channel,
            },
            None,
        );
        if !accept {
            svc.pair_denials.lock().unwrap().insert(
                (chat.remote, chat.local),
                PairDenialRecord {
                    last_denied_at: Instant::now(),
                    block_until: None,
                },
            );
            device.conversations.remove(&id);
        }
        Ok(())
    }

    pub(super) fn send(
        &mut self,
        svc: &ConnectionService,
        id: ConnectionId,
        caller: SessionId,
        body: String,
        now: String,
    ) -> Result<mpsc::Receiver<MessageId>> {
        let device = self.device(id)?;
        ensure!(device.online(), "Paired computer is offline");
        ensure!(device.delivery.available(), "Paired link busy");
        ensure!(
            !body.trim().is_empty() && body.len() <= MAX_BODY,
            "Message must be 1 to 32768 bytes"
        );
        let chat = device.conversations.get_mut(&id).unwrap();
        ensure!(caller == chat.local, "Sender is not a participant");
        let channel = chat.channel.context("Connection is not open")?;
        let (tx, rx) = mpsc::channel();
        if chat.owner {
            let message = chat.append(svc, caller, body.clone(), &now)?;
            device
                .delivery
                .push(id, Event::Message { channel, body }, Some((tx, message)));
        } else {
            ensure!(
                chat.submission.is_none(),
                "Previous delivery unconfirmed. Check the conversation."
            );
            let operation = Uuid::new_v4();
            chat.submission = Some((operation, body.clone(), tx));
            device.delivery.push(
                id,
                Event::Submit {
                    channel,
                    id: operation,
                    body,
                },
                None,
            );
        }
        Ok(rx)
    }

    pub(super) fn close(
        &mut self,
        svc: &ConnectionService,
        id: ConnectionId,
        caller: ConnectionCaller,
        now: String,
        reason: Option<String>,
    ) -> Result<()> {
        let device = self.device(id)?;
        let chat = &device.conversations[&id];
        if let ConnectionCaller::Session(who) = caller {
            ensure!(who == chat.local, "Sender is not a participant");
        }
        let channel = chat.channel.context("Connection is not open")?;
        let mut record = chat.record.clone();
        record.close(now, caller.into_closed_by(), reason)?;
        svc.repo.upsert_connection(&record)?;
        device.conversations.remove(&id);
        device.delivery.cancel(id);
        device.delivery.push(id, Event::Close { channel }, None);
        svc.notify(ConnectionEvent::StateChanged { connection_id: id });
        Ok(())
    }
}

#[cfg(test)]
mod tests;
