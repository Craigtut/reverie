use super::*;
use crate::{Action, Installation, Scope, Status, Target};
use std::sync::mpsc;

#[test]
fn reconnect_refreshes_scope_before_query_and_view_after_receipt() {
    let viewer = Viewer {
        shared: Arc::default(),
    };
    let owner = Uuid::new_v4();
    let endpoint = Uuid::new_v4();
    let operation_id = Uuid::new_v4();
    let project_id = Uuid::new_v4();
    let topic_id = Uuid::new_v4();
    let mut task = Task {
        viewer: Uuid::new_v4(),
        destination: "test".into(),
        invite: Invitation {
            owner,
            endpoint,
            target: Installation::Mac,
            secret: Uuid::new_v4(),
        },
        paired: false,
        credential: Uuid::new_v4(),
        shared: viewer.shared.clone(),
    };
    let timeout = Duration::from_secs(2);
    for resume in [false, true] {
        let connection = Uuid::new_v4();
        let (send, incoming) = mpsc::sync_channel(1);
        let (outgoing, receive) = mpsc::sync_channel(1);
        let link = ssh::Link::simulated(send, receive);
        let request = || incoming.recv_timeout(timeout).unwrap();
        let respond = |response: Response| {
            let mut packet = Vec::new();
            wire::send(&mut packet, &response).unwrap();
            outgoing.send(wire::receive(&mut &packet[..])).unwrap();
        };
        thread::scope(|scope| {
            let task = &mut task;
            let worker = scope.spawn(move || task.exchange(&link));
            assert!(matches!(request(), Request::Hello { .. }));
            respond(Response::Welcome {
                version: wire::VERSION,
                owner,
                endpoint,
            });
            assert!(matches!(
                (resume, request()),
                (false, Request::Pair { .. }) | (true, Request::Resume { .. })
            ));
            respond(Response::Granted {});
            assert!(matches!(request(), Request::Observe {}));
            respond(Response::Page {
                rows: vec![Row::Control {
                    connection,
                    scope: Scope {
                        project_id,
                        allow_stop: false,
                    },
                }],
                more: true,
            });
            assert!(viewer.state().workspace.is_none());
            respond(Response::Page {
                rows: vec![Row::Target(Target {
                    supports_initial_prompt: true,
                    topic_id,
                    agent: "agent".into(),
                    policy_revision: "1".into(),
                })],
                more: false,
            });
            if !resume {
                let deadline = Instant::now() + timeout;
                while viewer.state().workspace.is_none() {
                    assert!(Instant::now() < deadline);
                    thread::yield_now();
                }
                viewer
                    .command(Command {
                        owner,
                        connection,
                        operation_id,
                        action: Action::Create {
                            launch_policy_override: None,
                            project_id: Some(project_id),
                            topic_id,
                            agent: "agent".into(),
                            policy_revision: "1".into(),
                            prompt: "test".into(),
                        },
                    })
                    .unwrap();
                assert!(
                    matches!(request(), Request::Command { request } if request.operation_id == operation_id)
                );
            } else {
                assert!(
                    matches!(request(), Request::GetOperation { operation_id: id, connection: c, owner: o } if id == operation_id && c == connection && o == owner)
                );
                respond(Response::Receipt {
                    receipt: Receipt {
                        operation_id,
                        status: Status::Started,
                        topic_id: None,
                        session_id: Some(Uuid::new_v4()),
                        terminal_id: Some(Uuid::new_v4()),
                        message: None,
                    },
                });
                assert!(matches!(request(), Request::Observe {}));
                assert!(viewer.state().operation.unwrap().status == Status::Started);
            }
            outgoing
                .send(Err(io::ErrorKind::UnexpectedEof.into()))
                .unwrap();
            assert!(matches!(worker.join().unwrap(), Err(Failure::Lost)));
        });
        viewer.shared.state.lock().unwrap().offline();
    }
}
