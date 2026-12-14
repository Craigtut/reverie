//! One unsent request tied to the current connection. Once taken for
//! transmission, only its receipt can be queried, even after an I/O error.
use super::{Phase, Viewing};
use crate::Deadline;
use crate::{Action, Command, MAX_PROMPT_BYTES, Receipt, Status, Workspace, link::Request};
use std::time::Duration;
use uuid::Uuid;

const UNSENT: &str = "The remote action expired before it was sent.";
const STALE: &str = "The remote selection changed. Check it and try again.";
const QUEUE_LIMIT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Outbox {
    pub view: Viewing,
    queued: Option<(Deadline, Command)>,
    handed: Option<(Uuid, Uuid)>,
}

impl Outbox {
    pub fn enqueue(&mut self, request: Command) -> Result<(), &'static str> {
        if self.pending().is_some() {
            return Err("Wait for the current remote action to finish.");
        }
        if request.operation_id.is_nil() {
            return Err("Missing operation ID.");
        }
        if let Action::Create { prompt, .. } = &request.action
            && (prompt.len() > MAX_PROMPT_BYTES || prompt.contains('\0'))
        {
            return Err("Enter a prompt of up to 8192 bytes.");
        }
        if let Action::CreateTopic { title, .. } = &request.action
            && !crate::valid_topic_title(title)
        {
            return Err("Enter a topic name of up to 160 characters on one line.");
        }
        if !self.offered(&request) {
            return Err(STALE);
        }
        self.handed = None;
        self.view.operation = Some(Receipt {
            operation_id: request.operation_id,
            status: Status::Pending,
            topic_id: None,
            session_id: None,
            terminal_id: None,
            message: None,
        });
        self.queued = Some((Deadline::after(QUEUE_LIMIT), request));
        Ok(())
    }

    fn offered(&self, request: &Command) -> bool {
        let Some(workspace) = &self.view.workspace else {
            return false;
        };
        let Some(control) = &workspace.control else {
            return false;
        };
        if !matches!(self.view.phase, Phase::Online)
            || workspace.machine_id != request.owner
            || control.connection != request.connection
        {
            return false;
        }
        match &request.action {
            Action::CreateTopic { project_id, .. } => {
                workspace.projects.iter().any(|p| p.id == *project_id)
            }
            Action::Create {
                project_id,
                topic_id,
                agent,
                policy_revision,
                ..
            } => {
                workspace
                    .topics
                    .iter()
                    .any(|t| t.id == *topic_id && t.project_id == *project_id)
                    && control.targets.iter().any(|t| {
                        t.topic_id == *topic_id
                            && t.agent == *agent
                            && t.policy_revision == *policy_revision
                    })
            }
            Action::Resume {
                session_id,
                revision,
            } => control
                .resumes
                .iter()
                .any(|r| r.session_id == *session_id && r.revision == *revision),
            Action::Decide {
                session_id,
                terminal_id,
                request_id,
                ..
            } => control.approvals.iter().any(|a| {
                a.session_id == *session_id
                    && a.terminal_id == *terminal_id
                    && a.request_id == *request_id
            }),
            Action::Edit {
                session_id,
                topic_id,
                change,
            } => {
                let Some(session) = workspace
                    .sessions
                    .iter()
                    .find(|s| s.id == *session_id && s.topic_id == *topic_id)
                else {
                    return false;
                };
                match change {
                    crate::SessionEdit::Archive { terminal_id } => {
                        let current = control.runs.iter().find(|r| r.session_id == *session_id);
                        current.map(|r| r.terminal_id) == *terminal_id
                            && (session.status == "Running") == terminal_id.is_some()
                    }
                    _ => true,
                }
            }
            Action::Stop {
                session_id,
                terminal_id,
            } => control
                .runs
                .iter()
                .any(|r| r.session_id == *session_id && r.terminal_id == *terminal_id),
        }
    }

    fn pending(&self) -> Option<Uuid> {
        self.view
            .operation
            .as_ref()
            .filter(|r| r.status == Status::Pending)
            .map(|r| r.operation_id)
    }

    pub fn connected(&mut self, workspace: Workspace) {
        if workspace.control.is_none() {
            self.queued = None;
            self.view.operation = None;
        }
        self.view.workspace = Some(workspace);
        self.view.phase = Phase::Online;
        // A snapshot may have arrived while the command was waiting for I/O.
        if self
            .queued
            .as_ref()
            .is_some_and(|(at, request)| at.expired() || !self.offered(request))
        {
            self.queued = None;
            self.reject_unsent();
        }
    }

    pub(super) fn unsent(&mut self, connection: Uuid, operation: Uuid) -> bool {
        // A new link may already have looked up the operation. Unknown is
        // weaker evidence than a definite local failure on the original send.
        if self.handed != Some((connection, operation))
            || !self.view.operation.as_ref().is_some_and(|r| {
                r.operation_id == operation && matches!(r.status, Status::Pending | Status::Unknown)
            })
        {
            return false;
        }
        self.reject_unsent();
        true
    }

    pub(super) fn accept(&mut self, lookup: Option<Uuid>, receipt: Receipt) -> bool {
        if let Some(expected) = lookup {
            if receipt.operation_id != expected {
                return false;
            }
            // A late local failure may already have resolved this lookup.
            // Consume its matching reply without changing the newer state.
            if self.pending() != Some(expected) || self.queued.is_some() {
                return true;
            }
        }
        if self.pending() != Some(receipt.operation_id) || self.queued.is_some() {
            return false;
        }
        self.view.operation = Some(receipt);
        true
    }

    // Cancel only actions we still own. A sent action can complete while
    // the viewer is away, so keep its receipt lookup alive.
    pub fn suspend(&mut self) {
        if self.queued.take().is_some() {
            self.reject_unsent();
        }
    }

    pub fn offline(&mut self) {
        self.view.phase = Phase::Offline;
        self.view.workspace = None;
        // A coalescing watcher may only see the disconnected snapshot.
        // Preserve completed receipts and clear stale pending details.
        if self.queued.is_some() {
            self.suspend();
        } else if let Some(receipt) = &mut self.view.operation
            && receipt.status == Status::Pending
        {
            receipt.topic_id = None;
            receipt.session_id = None;
            receipt.terminal_id = None;
            receipt.message = None;
        }
    }

    pub(super) fn reject_unsent(&mut self) {
        if let Some(receipt) = &mut self.view.operation {
            self.handed = None;
            receipt.status = Status::Rejected;
            receipt.message = Some(UNSENT.into());
        }
    }

    /// Return the next handoff and whether an unsent action just expired.
    pub(super) fn next(&mut self) -> (Option<Request>, bool) {
        if let Some((at, request)) = self.queued.take() {
            if !at.expired() && self.offered(&request) {
                self.handed = Some((request.connection, request.operation_id));
                return (Some(Request::Command { request }), false);
            }
            self.reject_unsent();
            return (None, true);
        }
        if let Some(operation_id) = self.pending()
            && let Some(view) = &self.view.workspace
            && let Some(control) = &view.control
        {
            return (
                Some(Request::GetOperation {
                    owner: view.machine_id,
                    connection: control.connection,
                    operation_id,
                }),
                false,
            );
        }
        (None, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Control, Run, Target};

    fn fixture() -> (Workspace, Command) {
        let owner = Uuid::new_v4();
        let connection = Uuid::new_v4();
        let project_id = Uuid::new_v4();
        let topic_id = Uuid::new_v4();
        let control = Control {
            connection,
            resumes: vec![],
            unavailable: vec![],
            approvals: vec![],
            runs: vec![Run {
                session_id: Uuid::new_v4(),
                terminal_id: Uuid::new_v4(),
            }],
            targets: vec![Target {
                supports_initial_prompt: true,
                topic_id,
                agent: "agent".into(),
                policy_revision: "a".into(),
            }],
        };
        let workspace = Workspace {
            machine_id: owner,
            control: Some(control),
            projects: vec![],
            topics: vec![crate::Topic {
                launch_policy: Default::default(),
                id: topic_id,
                project_id: Some(project_id),
                title: "Topic".into(),
            }],
            sessions: vec![],
        };
        let command = Command {
            owner,
            connection,
            operation_id: Uuid::new_v4(),
            action: Action::Create {
                launch_policy_override: None,
                project_id: Some(project_id),
                topic_id,
                agent: "agent".into(),
                policy_revision: "a".into(),
                prompt: "sensitive".into(),
            },
        };
        (workspace, command)
    }

    #[test]
    fn create_topic_requires_a_visible_project_and_valid_title_until_send() {
        let (mut workspace, mut command) = fixture();
        let project_id = Uuid::new_v4();
        let mut state = Outbox::default();
        state.connected(workspace.clone());
        let create = |title: &str| Action::CreateTopic {
            project_id,
            title: title.into(),
        };
        command.action = create("First");
        assert!(state.enqueue(command.clone()).is_err());
        workspace.projects.push(crate::Project {
            id: project_id,
            name: "Project".into(),
        });
        state.connected(workspace.clone());
        for title in ["  ", "a\nb", "a\0b", &"a".repeat(161)] {
            command.action = create(title);
            assert!(state.enqueue(command.clone()).is_err());
        }
        command.action = create(&"é".repeat(160));
        state.enqueue(command).unwrap();
        workspace.projects.clear();
        state.connected(workspace);
        assert!(state.next().0.is_none());
        assert!(state.view.operation.unwrap().status == Status::Rejected);
    }

    #[test]
    fn lost_reply_queries_the_original_operation_on_the_new_connection() {
        let (mut workspace, command) = fixture();
        let mut state = Outbox::default();
        state.connected(workspace.clone());
        state.enqueue(command.clone()).unwrap();
        assert!(state.queued.is_some());
        assert!(
            !serde_json::to_string(&state.view)
                .unwrap()
                .contains("sensitive")
        );
        assert!(state.enqueue(command.clone()).is_err());
        let packet = serde_json::to_vec(&state.next().0.unwrap()).unwrap();
        assert!(
            matches!(serde_json::from_slice::<Request>(&packet).unwrap(), Request::Command { request } if request == command)
        );
        state.offline();
        assert!(state.view.workspace.is_none());
        let fresh = Uuid::new_v4();
        workspace.control.as_mut().unwrap().connection = fresh;
        state.connected(workspace);
        assert!(state.pending().is_some());
        assert!(
            matches!(state.next().0, Some(Request::GetOperation { connection, owner, operation_id })
            if connection == fresh && owner == command.owner && operation_id == command.operation_id)
        );
        let mut receipt = state.view.operation.clone().unwrap();
        receipt.operation_id = Uuid::new_v4();
        assert!(!state.accept(None, receipt.clone()));
        receipt.operation_id = command.operation_id;
        assert!(state.accept(None, receipt.clone()));
        assert!(state.queued.is_none());
        assert!(matches!(state.next().0, Some(Request::GetOperation { .. })));
        receipt.status = Status::Started;
        assert!(state.accept(None, receipt));
        assert!(state.next().0.is_none());
        assert!(state.enqueue(command).is_err());
    }

    #[test]
    fn suspend_cancels_only_unsent_actions() {
        let (workspace, command) = fixture();
        let mut state = Outbox::default();
        state.connected(workspace);
        state.enqueue(command.clone()).unwrap();
        state.suspend();
        assert!(state.next().0.is_none());
        assert!(matches!(
            state.view.operation.as_ref().unwrap().status,
            Status::Rejected
        ));
        let id = Uuid::new_v4();
        state
            .enqueue(Command {
                operation_id: id,
                ..command
            })
            .unwrap();
        assert!(matches!(state.next().0, Some(Request::Command { .. })));
        state.suspend();
        assert!(
            matches!(state.next().0, Some(Request::GetOperation {operation_id, ..}) if operation_id == id)
        );
    }

    #[test]
    fn stale_or_unsent_commands_never_cross_connections() {
        let (mut workspace, command) = fixture();
        let mut state = Outbox::default();
        assert!(state.enqueue(command.clone()).is_err());
        state.connected(workspace.clone());
        state.enqueue(command.clone()).unwrap();
        state.offline();
        state.connected(workspace.clone());
        assert!(state.next().0.is_none());
        state.enqueue(command.clone()).unwrap();
        state.queued.as_mut().unwrap().0 = Deadline::after(Duration::ZERO);
        assert!(state.next().0.is_none());
        assert!(state.view.operation.as_ref().unwrap().status == Status::Rejected);
        state.enqueue(command.clone()).unwrap();
        workspace.control.as_mut().unwrap().targets[0].policy_revision = "b".into();
        state.connected(workspace.clone());
        assert!(state.queued.is_none());
        assert!(state.next().0.is_none());
        assert!(state.enqueue(command.clone()).is_err());
        workspace.control = None;
        state.connected(workspace);
        assert!(state.view.operation.is_none());
        assert!(state.enqueue(command).is_err());
    }

    #[test]
    fn archive_cannot_stop_a_replacement_run() {
        let (mut workspace, mut command) = fixture();
        let run = workspace.control.as_ref().unwrap().runs[0];
        let topic_id = workspace.topics[0].id;
        workspace.sessions.push(
            serde_json::from_value(serde_json::json!({
                "id":run.session_id, "topicId":topic_id, "title":"Active", "agent":"agent",
                "status":"Running", "customTitle":false
            }))
            .unwrap(),
        );
        let mut state = Outbox::default();
        state.connected(workspace);
        for terminal_id in [None, Some(Uuid::new_v4()), Some(run.terminal_id)] {
            command.action = Action::Edit {
                session_id: run.session_id,
                topic_id,
                change: crate::SessionEdit::Archive { terminal_id },
            };
            assert_eq!(
                state.enqueue(command.clone()).is_ok(),
                terminal_id == Some(run.terminal_id)
            );
        }
    }

    #[test]
    fn check_machine_prompt_bytes_and_exact_stop_offer() {
        let (mut workspace, mut command) = fixture();
        let mut state = Outbox::default();
        state.connected(workspace.clone());
        assert!(
            state
                .enqueue(Command {
                    owner: Uuid::new_v4(),
                    ..command.clone()
                })
                .is_err()
        );
        if let Action::Create { prompt, .. } = &mut command.action {
            *prompt = "é".repeat(MAX_PROMPT_BYTES / 2 + 1);
        }
        assert!(state.enqueue(command.clone()).is_err());
        let Run {
            session_id,
            terminal_id,
        } = workspace.control.as_ref().unwrap().runs[0];
        command.action = Action::Stop {
            session_id,
            terminal_id: Uuid::new_v4(),
        };
        assert!(state.enqueue(command.clone()).is_err());
        command.action = Action::Stop {
            session_id,
            terminal_id,
        };
        workspace.control.as_mut().unwrap().runs.clear();
        state.connected(workspace.clone());
        assert!(state.enqueue(command.clone()).is_err());
        workspace.control.as_mut().unwrap().runs.push(Run {
            session_id,
            terminal_id,
        });
        state.connected(workspace);
        state.enqueue(command).unwrap();
        assert!(matches!(state.next().0, Some(Request::Command { .. })));
    }

    #[test]
    fn i11_local_failure_and_replacement_lookup_converge_in_both_orders() {
        for local_first in [false, true] {
            let (mut workspace, command) = fixture();
            let op = command.operation_id;
            let mut out = Outbox::default();
            out.connected(workspace.clone());
            out.enqueue(command.clone()).unwrap();
            assert!(matches!(out.next().0, Some(Request::Command { .. })));
            out.offline();
            workspace.control.as_mut().unwrap().connection = Uuid::new_v4();
            out.connected(workspace);
            assert!(
                matches!(out.next().0, Some(Request::GetOperation { operation_id, .. }) if operation_id == op)
            );
            let mut receipt = out.view.operation.clone().unwrap();
            receipt.status = Status::Unknown;
            if local_first {
                assert!(out.unsent(command.connection, op));
            }
            assert!(!out.accept(Some(Uuid::new_v4()), receipt.clone()));
            assert!(out.accept(Some(op), receipt));
            if !local_first {
                assert!(out.unsent(command.connection, op));
            }
            out.offline();
            let result = out.view.operation.as_ref().unwrap();
            assert!(result.status == Status::Rejected && result.message.as_deref() == Some(UNSENT));
            assert!(out.next().0.is_none());
        }
    }

    #[test]
    fn i11_final_receipt_survives_immediate_disconnect() {
        let (workspace, command) = fixture();
        let mut out = Outbox::default();
        out.connected(workspace);
        out.enqueue(command.clone()).unwrap();
        assert!(matches!(out.next().0, Some(Request::Command { .. })));
        let mut receipt = out.view.operation.clone().unwrap();
        receipt.status = Status::Started;
        assert!(out.accept(None, receipt));
        out.offline();
        assert!(!out.unsent(command.connection, command.operation_id));
        assert!(out.view.operation.unwrap().status == Status::Started);
    }

    #[test]
    fn local_failure_survives_disconnect_and_expiry_notifies_without_replay() {
        let (workspace, command) = fixture();
        for disconnected in [true, false] {
            let mut out = Outbox::default();
            out.connected(workspace.clone());
            out.enqueue(command.clone()).unwrap();
            assert!(matches!(out.next(), (Some(Request::Command { .. }), false)));
            if disconnected {
                out.offline();
            }
            assert!(!out.unsent(Uuid::new_v4(), command.operation_id));
            assert!(!out.unsent(command.connection, Uuid::new_v4()));
            assert!(out.unsent(command.connection, command.operation_id));
            out.offline();
            out.connected(workspace.clone());
            assert!(out.view.operation.as_ref().unwrap().status == Status::Rejected);
            assert!(matches!(out.next(), (None, false)));
            out.enqueue(command.clone()).unwrap();
            out.queued.as_mut().unwrap().0 = Deadline::after(Duration::ZERO);
            assert!(matches!(out.next(), (None, true)));
            out.offline();
            assert!(out.view.operation.unwrap().status == Status::Rejected);
        }
    }
}
