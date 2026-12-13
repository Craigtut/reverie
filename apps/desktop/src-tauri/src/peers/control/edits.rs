//! The owner serializes a tab close with launch and Quit. Never hold the
//! SQLite writer while waiting for the terminal host to commit its exit.
use super::*;
use anyhow::{Context, ensure};
use reverie_core::time::now_iso8601;
use reverie_peer::SessionEdit;

impl<H: RunHost> OwnerControl<H> {
    fn editable(&self, topic: Uuid, id: Uuid) -> anyhow::Result<Session> {
        let snapshot = self.repo.load_snapshot()?;
        ensure!(self.grant.can_control(&snapshot, id), "Session unavailable");
        snapshot
            .sessions
            .into_iter()
            .find(|s| s.id == id && s.focus_id == topic)
            .context("Session moved")
    }

    pub(super) fn edit(
        &self,
        permit: Permit<'_>,
        key: PeerKey,
        digest: Vec<u8>,
        topic: Uuid,
        id: Uuid,
        change: SessionEdit,
    ) -> anyhow::Result<Receipt> {
        let mut writer = self.repo.begin_write()?;
        let mut session = self.editable(topic, id)?;
        let mut record = PeerRecord {
            digest,
            subject: id,
            terminal: Uuid::nil(),
            status: PeerStatus::Edited,
        };
        match change {
            SessionEdit::SetLaunchPolicy { policy } => {
                ensure!(
                    self.host.ready_to_resume(id)
                        && session.status != reverie_core::SessionStatus::Running,
                    "Stop the agent before changing launch settings"
                );
                session.launch_policy_override = (policy != Default::default()).then_some(policy);
            }
            SessionEdit::Rename { title } => {
                ensure!(
                    title.chars().count() <= 160 && !title.chars().any(char::is_control),
                    "Invalid title"
                );
                session.rename(title);
            }
            SessionEdit::FollowUp { marked } => session.flagged_at = marked.then(now_iso8601),
            SessionEdit::SetAside => session.set_aside(Some(now_iso8601())),
            SessionEdit::Archive { terminal_id } => {
                if let Some(terminal) = terminal_id {
                    ensure!(
                        !terminal.is_nil() && self.host.live(id, terminal),
                        "Run changed"
                    );
                    record.terminal = terminal;
                    record.status = PeerStatus::Stopping;
                    permit
                        .reserve(|| self.repo.reserve_peer_operation(&key, &record, None))
                        .context("Revoked")??;
                    drop(writer);
                    if !self.host.stop(terminal) {
                        record.status = PeerStatus::StopFailed;
                        self.repo.finish_peer_operation(&key, record.status)?;
                        return Ok(receipt(key.operation, &record));
                    }
                    writer = self.repo.begin_write()?;
                    // Preserve the final native reference, activity and any
                    // concurrent local edits made while the process exited.
                    session = self.editable(topic, id)?;
                    record.status = PeerStatus::Edited;
                }
                ensure!(
                    self.host.ready_to_resume(id)
                        && session.status != reverie_core::SessionStatus::Running,
                    "Run still active or unresolved"
                );
                session.archived = true;
            }
        }
        let save = || self.repo.commit_peer_edit(&key, &record, &session);
        if record.terminal.is_nil() {
            permit.reserve(save).context("Revoked")??;
        } else {
            // An exact-run archive was accepted at the stop reservation.
            save()?;
        }
        drop(writer);
        self.host.changed();
        Ok(receipt(key.operation, &record))
    }
}
