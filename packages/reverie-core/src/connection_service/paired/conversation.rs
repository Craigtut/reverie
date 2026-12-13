//! The accepting device sequences both directions. A remote commit can
//! confirm only an outstanding local submission, never supply its contents.
use super::*;

pub(super) struct Conversation {
    pub record: Connection,
    pub local: SessionId,
    pub remote: Uuid,
    pub owner: bool,
    pub offer: Uuid,
    pub channel: Option<Uuid>,
    pub submission: Option<(Uuid, String, mpsc::Sender<MessageId>)>,
    sequence: u64,
}

impl Conversation {
    pub fn requested(
        svc: &ConnectionService,
        local: &Local,
        session: SessionId,
        name: &str,
        contact: &Contact,
        offer: Uuid,
        owner: bool,
        reason: &str,
        now: &str,
        expires: &str,
    ) -> Result<Self> {
        ensure!(
            !reason.trim().is_empty() && reason.len() <= MAX_REASON,
            "Invalid connection reason"
        );
        let remote = contact.alias;
        let (source, target, request) = if owner {
            (remote, session, Uuid::new_v4())
        } else {
            (session, remote, offer)
        };
        let mut record = Connection::agent_requested(
            source,
            target,
            reason,
            ConnectionPolicy::AlwaysAsk,
            request,
            now,
            expires,
        );
        record.initiator = ConnectionInitiator::Agent {
            session_id: source,
            remote: Some(RemoteAddress {
                device_name: name.into(),
                remote_title: contact.address.session_title.clone(),
                local_title: local.address.session_title.clone(),
            }),
        };
        svc.repo.upsert_connection(&record)?;
        svc.pending.lock().unwrap().insert(
            request,
            PendingState::Waiting {
                connection_id: record.id,
            },
        );
        svc.notify(ConnectionEvent::RequestsChanged);
        Ok(Self {
            record,
            local: session,
            remote,
            owner,
            offer,
            channel: None,
            submission: None,
            sequence: 0,
        })
    }

    pub fn decide(
        &mut self,
        svc: &ConnectionService,
        channel: Option<Uuid>,
        now: &str,
        reason: Option<String>,
    ) -> Result<()> {
        let request = self
            .record
            .pending_request
            .as_ref()
            .context("Already decided")?;
        let mut record = self.record.clone();
        let decision = if channel.is_some() {
            record.accept(now)?;
            DecisionResult::Allowed(record.id)
        } else {
            record.deny(now, ConnectionClosedBy::User, reason)?;
            DecisionResult::Denied
        };
        svc.repo.upsert_connection(&record)?;
        svc.pending.lock().unwrap().insert(
            request.request_id,
            PendingState::Decided {
                connection_id: record.id,
                decision,
            },
        );
        self.record = record;
        self.channel = channel;
        svc.decisions.notify_all();
        svc.notify(ConnectionEvent::RequestsChanged);
        svc.notify(ConnectionEvent::StateChanged {
            connection_id: self.record.id,
        });
        Ok(())
    }

    pub fn retire(&mut self, svc: &ConnectionService) {
        let now = SystemClock.now_iso8601();
        if self.record.pending_request.is_some() {
            let _ = self.decide(svc, None, &now, Some("Paired session unavailable".into()));
        } else if self.record.is_open() {
            let _ = self.record.close(
                now,
                ConnectionClosedBy::Policy {
                    reason: "Paired connection ended".into(),
                },
                None,
            );
            let _ = svc.repo.upsert_connection(&self.record);
            svc.notify(ConnectionEvent::StateChanged {
                connection_id: self.record.id,
            });
        }
    }

    pub fn append(
        &mut self,
        svc: &ConnectionService,
        from: SessionId,
        body: String,
        now: &str,
    ) -> Result<MessageId> {
        ensure!(
            self.record.is_open() && !body.trim().is_empty() && body.len() <= MAX_BODY,
            "Invalid message"
        );
        let to = self
            .record
            .other_participant(from)
            .context("Unknown participant")?;
        let message =
            ConnectionMessage::new(self.record.id, from, to, body, now, self.sequence + 1);
        svc.repo.append_message(&message)?;
        self.sequence = message.sequence;
        svc.notify(ConnectionEvent::StateChanged {
            connection_id: self.record.id,
        });
        Ok(message.id)
    }
}

impl Device {
    /// Return true only when a direct reply reached the local transcript.
    /// Submissions have a separate commit event to preserve ordering.
    pub(super) fn apply(
        &mut self,
        svc: &ConnectionService,
        local: &HashMap<SessionId, Local>,
        event: Event,
    ) -> Result<bool> {
        let now = SystemClock.now_iso8601();
        match event {
            Event::Cancelled => (),
            Event::Invite {
                from,
                to,
                offer,
                reason,
                expires,
            } => {
                ensure!(
                    !offer.is_nil() && expires.len() <= 64 && self.delivery.available(),
                    "Invalid invitation"
                );
                let pair = self
                    .contacts
                    .get(&from)
                    .zip(local.iter().find(|(_, l)| l.token == to));
                if let Some((contact, (&session, registration))) = pair
                    && self.conversations.len() < MAX_PENDING
                    && !self.conversations.values().any(|c| {
                        c.offer == offer || (c.remote == contact.alias && c.local == session)
                    })
                    && svc.pair_block_until(contact.alias, session).is_none()
                {
                    let chat = Conversation::requested(
                        svc,
                        registration,
                        session,
                        &self.name,
                        contact,
                        offer,
                        true,
                        &reason,
                        &now,
                        &expires,
                    )?;
                    self.conversations.insert(chat.record.id, chat);
                } else {
                    self.delivery.push(
                        offer,
                        Event::Decision {
                            offer,
                            accepted: None,
                        },
                        None,
                    );
                }
            }
            Event::Decision { offer, accepted } => {
                if let Some(key) = accepted {
                    ensure!(
                        !key.is_nil()
                            && !self.conversations.values().any(|c| c.channel == Some(key)),
                        "Invalid channel"
                    );
                }
                let Some(chat) = self
                    .conversations
                    .values_mut()
                    .find(|c| !c.owner && c.offer == offer && c.channel.is_none())
                else {
                    return Ok(false);
                };
                chat.decide(svc, accepted, &now, None)?;
                if accepted.is_none() {
                    let id = chat.record.id;
                    self.conversations.remove(&id);
                }
            }
            Event::Close { channel } => {
                self.retire(svc, |chat| chat.channel == Some(channel));
            }
            Event::Submit { channel, id, body } => {
                let Some(chat) = self
                    .conversations
                    .values_mut()
                    .find(|c| c.owner && c.channel == Some(channel))
                else {
                    return Ok(false);
                };
                ensure!(self.delivery.available(), "Delivery queue full");
                chat.append(svc, chat.remote, body, &now)?;
                self.delivery
                    .push(chat.record.id, Event::Commit { channel, id }, None);
            }
            Event::Message { channel, body } => {
                if let Some(chat) = self
                    .conversations
                    .values_mut()
                    .find(|c| !c.owner && c.channel == Some(channel))
                {
                    chat.append(svc, chat.remote, body, &now)?;
                    return Ok(true);
                }
            }
            Event::Commit { channel, id } => {
                let Some(chat) = self
                    .conversations
                    .values_mut()
                    .find(|c| !c.owner && c.channel == Some(channel))
                else {
                    return Ok(false);
                };
                let (_, body, tx) = chat
                    .submission
                    .as_ref()
                    .filter(|(op, _, _)| *op == id)
                    .context("Unknown submission")?
                    .clone();
                let message = chat.append(svc, chat.local, body, &now)?;
                chat.submission = None;
                let _ = tx.send(message);
            }
        }
        Ok(false)
    }
}
