use super::*;
use crate::{
    WorkspaceSnapshot,
    approval::{ApprovalDecision, ApprovalKey, ApprovalRegistry},
    peer::{Controller, Permit},
};
use reverie_peer::{
    Action, Command, Control, Receipt, Status,
    link::{self, Kind, Request},
};
use std::sync::mpsc;
use tokio::sync::oneshot;

struct Question {
    approvals: ApprovalRegistry,
    key: ApprovalKey,
    terminal: Uuid,
    accept_first: bool,
    pause: Mutex<Option<(oneshot::Sender<()>, mpsc::Receiver<()>)>>,
}

impl Question {
    fn pause(&self) {
        let (here, resume) = self.pause.lock().unwrap().take().unwrap();
        here.send(()).unwrap();
        resume.recv_timeout(Duration::from_secs(10)).unwrap();
    }
}

impl Controller for Question {
    fn describe(&self, _: Uuid, _: &WorkspaceSnapshot) -> Control {
        unreachable!("only the control stream is open")
    }

    fn handle(&self, permit: Permit<'_>, operation_id: Uuid, action: Option<Action>) -> Receipt {
        let Some(Action::Decide {
            session_id,
            terminal_id,
            request_id,
            allow: true,
        }) = action
        else {
            panic!("expected an approval")
        };
        assert_eq!(terminal_id, self.terminal);
        assert_eq!((session_id, request_id), self.key);
        assert!(self.approvals.is_pending(&self.key));
        if !self.accept_first {
            self.pause();
        }
        let answer = permit.reserve(|| {
            if self.accept_first {
                self.pause();
            }
            self.approvals.resolve(&self.key, ApprovalDecision::Allow)
        });
        assert_eq!(answer, self.accept_first.then_some(true));
        Receipt {
            operation_id,
            status: if answer == Some(true) {
                Status::Answered
            } else {
                Status::Rejected
            },
            topic_id: None,
            session_id: Some(session_id),
            terminal_id: Some(terminal_id),
            message: None,
        }
    }
}

#[tokio::test]
async fn i6_removal_orders_one_shot_tool_decisions_in_both_directions() {
    for accept_first in [false, true] {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let (here, paused) = oneshot::channel();
        let (resume, wait) = mpsc::channel();
        let question = Arc::new(Question {
            approvals: ApprovalRegistry::new(),
            key: (Uuid::new_v4(), "perm-test".into()),
            terminal: Uuid::new_v4(),
            accept_first,
            pause: Mutex::new(Some((here, wait))),
        });
        let waiter = question.approvals.register(question.key.clone());
        let owner = control::host(b.machine.id, question.clone(), None);
        let mut stream = left.open(Kind::Control).await.unwrap();
        let task = tokio::spawn(owner.control(
            right.accept().await.unwrap(),
            a.machine.id,
            right.context(),
        ));
        let request = Request::Command {
            request: Command {
                owner: b.machine.id,
                connection: Uuid::from_bytes(*left.id().as_bytes()),
                operation_id: Uuid::new_v4(),
                action: Action::Decide {
                    session_id: question.key.0,
                    terminal_id: question.terminal,
                    request_id: question.key.1.clone(),
                    allow: true,
                },
            },
        };
        stream
            .write(&link::command(&request).unwrap())
            .await
            .unwrap();
        timeout(Duration::from_secs(5), paused)
            .await
            .unwrap()
            .unwrap();
        let removal = timeout(
            Duration::from_secs(5),
            b.node.remove(right.context().pairing()),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(removal.durable, Outcome::Committed);
        assert!(question.approvals.is_pending(&question.key));
        resume.send(()).unwrap();
        // The retired stream cannot carry a receipt. Join the worker before
        // inspecting the hook waiter, so a late answer cannot escape the test.
        let result = timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            result,
            Err(device_link::Error::Offline | device_link::Error::Retired)
        ));
        assert_eq!(
            question
                .approvals
                .resolve(&question.key, ApprovalDecision::Deny),
            !accept_first
        );
        assert_eq!(
            waiter.wait(Duration::ZERO),
            Some(if accept_first {
                ApprovalDecision::Allow
            } else {
                ApprovalDecision::Deny
            })
        );
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
    }
}
