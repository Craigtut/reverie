//! The pairing controller the WebView drives through `device_link_action`.
//! The WebView only sees an explicit invitation response, an approved
//! display projection and local operation handles: never a key, a secret or
//! an invitation it did not ask to display.
use crate::{PeerSnapshot, device_views::DeviceViews, previews::PreviewCache, qr};
use device_link::{
    AttemptId, AttemptProgress, AttemptStatus, Error, Join, Outcome, PairedNode, PairingId, Phase,
    Review, Role, SavedGrant, Snapshot,
};
use reverie_peer::link::{DeviceKind, Machine};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    Host,
    Join { invitation: String },
    Review { operation: Uuid },
    Approve { decision: Uuid },
    Decline { decision: Uuid },
    Cancel { operation: Uuid },
    Progress { operation: Uuid },
    Remove { pairing: Uuid },
    Status,
}

#[derive(Serialize)]
#[serde(
    tag = "result",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Reply {
    Checking,
    Invitation {
        operation: Uuid,
        text: String,
        qr: Vec<String>,
        expires: u64,
    },
    Started {
        operation: Uuid,
    },
    Refreshed,
    Review {
        decision: Uuid,
        name: String,
        kind: &'static str,
        access: &'static str,
        number: String,
        expires: u64,
    },
    Progress {
        attempt: Progress,
    },
    Removed {
        durable: &'static str,
        suspended: bool,
        cleanup_complete: bool,
    },
    Status {
        revision: String,
        operation: Option<Uuid>,
        attempt: Progress,
        grants: Vec<Grant>,
        uncertain: bool,
        cleanup_pending: bool,
    },
}

impl Reply {
    /// Nothing saved and nothing running: a first launch before pairing.
    pub fn idle() -> Self {
        Self::Status {
            revision: "idle".to_owned(),
            operation: None,
            grants: vec![],
            attempt: Progress {
                phase: "idle",
                attempt: None,
                pairing: None,
                saved: None,
                peer_confirmed: false,
            },
            uncertain: false,
            cleanup_pending: false,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: &'static str,
    pub attempt: Option<Uuid>,
    pub pairing: Option<Uuid>,
    pub saved: Option<Uuid>,
    pub peer_confirmed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub name: String,
    pub kind: &'static str,
    pub connected: bool,
    pub version_mismatch: bool,
    pub attempt: Uuid,
    pub pairing: Uuid,
    pub peer_confirmed: bool,
    pub suspended: bool,
}

impl Grant {
    fn from_saved(grant: &SavedGrant, status: &Snapshot) -> Result<Self, Error> {
        let (machine, name) = Machine::approved(&grant.binding).map_err(|_| Error::Store)?;
        Ok(Self {
            name: name.to_owned(),
            kind: match machine.kind {
                DeviceKind::Desktop => "desktop",
                DeviceKind::Phone => "phone",
            },
            connected: status.is_connected(grant.pairing) && !grant.suspended,
            version_mismatch: status.version_mismatch(grant.pairing) && !grant.suspended,
            attempt: Uuid::from_bytes(*grant.attempt.as_bytes()),
            pairing: Uuid::from_bytes(*grant.pairing.as_bytes()),
            peer_confirmed: grant.peer_confirmed,
            suspended: grant.suspended,
        })
    }
}

impl From<AttemptStatus> for Progress {
    fn from(value: AttemptStatus) -> Self {
        let phase = match value.phase {
            Phase::Idle => "idle",
            Phase::Open => "open",
            Phase::Claimed => "claimed",
            Phase::Reviewing => "reviewing",
            Phase::Approved => "approved",
            Phase::Saving => "saving",
            Phase::Writing => "writing",
            Phase::Saved => "saved",
            Phase::Uncertain => "uncertain",
            Phase::Done => "done",
            Phase::Cancelled => "cancelled",
            Phase::Failed => "failed",
            Phase::Expired => "expired",
        };
        Self {
            phase,
            attempt: value.attempt.map(|a| Uuid::from_bytes(*a.as_bytes())),
            pairing: value.pairing.map(|p| Uuid::from_bytes(*p.as_bytes())),
            saved: value.saved.map(|p| Uuid::from_bytes(*p.as_bytes())),
            peer_confirmed: value.peer_confirmed,
        }
    }
}

struct LocalAttempt {
    operation: Uuid,
    attempt: AttemptId,
    displayed: Option<(Uuid, Review)>,
}

fn comparison(number: u32) -> String {
    format!("{number:06}")
}

// What approving lets the reviewed device do, from this device's side. A
// computer grants access to its workspace; a phone gains access to one.
fn access(local: DeviceKind) -> &'static str {
    match local {
        DeviceKind::Desktop => {
            "This device can view workspaces, control eligible terminals and run agents that can change files, including in future projects."
        }
        DeviceKind::Phone => {
            "This phone can view the computer's workspaces, control eligible terminals and run agents that can change its files, including in future projects. The computer gets no access to this phone."
        }
    }
}

#[derive(Default)]
struct Actions {
    current: Option<LocalAttempt>,
    votes: VecDeque<(Uuid, AttemptProgress)>,
}

impl Actions {
    fn track(&mut self, operation: Uuid, progress: AttemptProgress) -> Reply {
        // Retain only status, never the invitation or review. The durable
        // grant also carries the attempt ID across application restarts.
        self.votes.retain(|(id, _)| *id != operation);
        if self.votes.len() == 16 {
            self.votes.pop_front();
        }
        let attempt = progress.snapshot().into();
        self.votes.push_back((operation, progress));
        Reply::Progress { attempt }
    }
}

pub struct Pairing {
    node: PairedNode,
    local: DeviceKind,
    actions: Mutex<Actions>,
    views: DeviceViews,
}

impl Pairing {
    pub fn new(node: PairedNode, local: DeviceKind, cache: PreviewCache) -> Self {
        Self {
            node,
            local,
            actions: Mutex::default(),
            views: DeviceViews::new(cache),
        }
    }

    pub fn node(&self) -> &PairedNode {
        &self.node
    }

    /// Read the live roster and saved names on a blocking worker.
    pub fn snapshot(
        &self,
        epoch: u32,
        name: String,
        viewer: impl Fn(PairingId) -> Option<std::sync::Arc<reverie_peer::Viewer>>,
    ) -> PeerSnapshot {
        self.views.snapshot(&self.node, epoch, name, viewer)
    }

    /// `cleared` runs after the node has fenced a removed grant. It releases
    /// the app's own views of it and reports whether they are all gone.
    pub async fn perform<F: Future<Output = bool>>(
        &self,
        action: Action,
        cleared: impl FnOnce(PairingId) -> F,
    ) -> Result<Reply, Error> {
        // A removal waits for the trust writer, never for a review response.
        if let Action::Remove { pairing } = action {
            let id = PairingId::from_bytes(*pairing.as_bytes());
            let removal = self.node.remove(id).await?;
            let forgotten = self.views.forget(pairing).await;
            let cleared = cleared(id).await;
            return Ok(Reply::Removed {
                durable: match removal.durable {
                    Outcome::Committed => "committed",
                    Outcome::Failed => "failed",
                    Outcome::Unknown => "unknown",
                },
                suspended: removal.suspended,
                cleanup_complete: removal.cleanup.is_ok() && cleared && forgotten,
            });
        }
        let mut actions = self.actions.try_lock().map_err(|_| Error::Deferred)?;
        if matches!(action, Action::Host | Action::Join { .. })
            && self.node.status().snapshot().trust.uncertain
        {
            return Err(Error::Uncertain);
        }
        let slot = &mut actions.current;
        match action {
            Action::Host => {
                let invitation = self.node.host().await?;
                let Some((text, qr)) = invitation
                    .display(|text| qr::rows(text).map(|rows| (text.to_owned(), rows)))?
                else {
                    self.node.cancel(invitation.attempt).await?;
                    return Err(Error::Limit);
                };
                let operation = Uuid::new_v4();
                *slot = Some(LocalAttempt {
                    operation,
                    attempt: invitation.attempt,
                    displayed: None,
                });
                Ok(Reply::Invitation {
                    operation,
                    text,
                    qr,
                    expires: invitation.expires,
                })
            }
            Action::Join { invitation } => match self.node.join(&invitation).await? {
                Join::RoutesRefreshed(_) => Ok(Reply::Refreshed),
                Join::AttemptStarted(attempt) => {
                    let operation = Uuid::new_v4();
                    *slot = Some(LocalAttempt {
                        operation,
                        attempt,
                        displayed: None,
                    });
                    Ok(Reply::Started { operation })
                }
            },
            Action::Review { operation } => {
                let local = slot
                    .as_mut()
                    .filter(|l| l.operation == operation)
                    .ok_or(Error::Retired)?;
                let (review, progress) = self.node.review_with_progress().await?;
                if review.attempt != local.attempt {
                    return Err(Error::Retired);
                }
                let decision = Uuid::new_v4();
                let kind = match review.enrollment.role {
                    Role::Both => "desktop",
                    Role::Viewer => "phone",
                    Role::AcceptOnly | Role::DialOnly => return Err(Error::Policy),
                };
                let reply = Reply::Review {
                    decision,
                    kind,
                    name: review.enrollment.name.clone(),
                    access: access(self.local),
                    number: comparison(review.number),
                    expires: review.expires,
                };
                local.displayed = Some((decision, review));
                actions.track(operation, progress);
                Ok(reply)
            }
            Action::Approve { decision } | Action::Decline { decision } => {
                let local = slot.as_mut().ok_or(Error::Retired)?;
                let (_, review) = local
                    .displayed
                    .take_if(|(id, _)| *id == decision)
                    .ok_or(Error::Retired)?;
                let progress = if matches!(action, Action::Approve { .. }) {
                    self.node.approve(review).await?
                } else {
                    self.node.decline(review).await?
                };
                Ok(Reply::Progress {
                    attempt: progress.snapshot().into(),
                })
            }
            Action::Cancel { operation } => {
                let local = slot
                    .as_mut()
                    .filter(|l| l.operation == operation)
                    .ok_or(Error::Retired)?;
                local.displayed = None;
                let progress = self.node.cancel(local.attempt).await?;
                Ok(actions.track(operation, progress))
            }
            Action::Progress { operation } => {
                let (_, progress) = actions
                    .votes
                    .iter()
                    .find(|(id, _)| *id == operation)
                    .ok_or(Error::Retired)?;
                Ok(Reply::Progress {
                    attempt: progress.snapshot().into(),
                })
            }
            Action::Status => {
                let snapshot = self.node.status().snapshot();
                if snapshot.attempt.phase != Phase::Reviewing
                    && let Some(local) = slot.as_mut()
                {
                    local.displayed = None;
                }
                let grants = snapshot
                    .trust
                    .grants
                    .iter()
                    .map(|grant| Grant::from_saved(grant, &snapshot))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Reply::Status {
                    revision: snapshot.revision.to_string(),
                    operation: slot
                        .as_ref()
                        .filter(|l| Some(l.attempt) == snapshot.attempt.attempt)
                        .map(|l| l.operation),
                    attempt: snapshot.attempt.into(),
                    grants,
                    uncertain: snapshot.trust.uncertain,
                    cleanup_pending: snapshot.trust.cleanup_pending,
                })
            }
            Action::Remove { .. } => unreachable!(),
        }
    }

    /// Ask the node to dial a saved device now rather than on its schedule.
    pub async fn retry(&self, id: Uuid) -> Result<(), &'static str> {
        let snapshot = self.node.status().snapshot();
        let grant = snapshot
            .trust
            .grants
            .iter()
            .find(|g| !g.suspended && *g.pairing.as_bytes() == *id.as_bytes())
            .ok_or("Device unavailable.")?;
        self.node
            .reconnect(grant.peer)
            .await
            .map_err(|_| "Could not reconnect.")
    }
}

/// The message a WebView may show for a failed action. Never a raw error.
pub fn message(error: Error) -> &'static str {
    match error {
        Error::Deferred => "Device links are busy. Try again.",
        Error::Retired | Error::Timeout => "This pairing request is no longer current.",
        Error::Store | Error::Uncertain => "Check saved devices before trying again.",
        _ => "Could not complete the device link request.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i4_comparison_preserves_leading_zeroes() {
        assert_eq!(comparison(0), "000000");
        assert_eq!(comparison(7), "000007");
        assert_eq!(comparison(999_999), "999999");
    }
}
