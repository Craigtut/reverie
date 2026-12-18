use super::*;
use crate::connection_repository::InMemoryConnectionRepository;

#[test]
fn lost_ack_replays_once_and_a_closed_recipient_cannot_confirm_a_reply() {
    let session = Uuid::new_v4();
    let link = Uuid::new_v4();
    let make = |peer: Uuid| {
        let svc = ConnectionService::new(Arc::new(InMemoryConnectionRepository::new()));
        svc.set_agent_messaging_enabled(true).unwrap();
        svc.register_session(RegisteredSession {
            session_id: session,
            secret: Uuid::new_v4().to_string(),
            address: SessionAddress {
                agent_kind: AgentKind::ClaudeCode,
                project_id: None,
                project_name: None,
                focus_id: Uuid::new_v4(),
                focus_title: "General".into(),
                session_title: "Work".into(),
            },
        });
        svc.agent_online(peer, "Peer", Uuid::new_v4(), link);
        svc
    };
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let (caller, owner) = (make(b), make(a));
    let forward = || {
        owner
            .agent_receive(a, link, caller.agent_exchange(b, link).unwrap())
            .unwrap()
    };
    let reverse = || {
        caller
            .agent_receive(b, link, owner.agent_exchange(a, link).unwrap())
            .unwrap()
    };
    forward();
    reverse();
    let alias = caller.list_peers(session, PeerScope::Paired).unwrap()[0].session_id;
    let RequestOutcome::Pending { connection_id, .. } = caller
        .request_connection(session, alias, "Check", "now", "later")
        .unwrap()
    else {
        panic!()
    };
    forward();
    let request = owner
        .list_pending_requests()
        .unwrap()
        .pop()
        .unwrap()
        .pending_request
        .unwrap();
    let target = owner
        .accept_request(request.request_id, DecisionBy::User, "now")
        .unwrap();
    reverse();
    forward();

    let reply = || {
        owner
            .paired
            .lock()
            .unwrap()
            .send(&owner, target, session, "Hello".into(), "now".into())
            .unwrap()
    };
    let confirmed = reply();
    reverse();
    // Lose the first receipt. The sender retransmits the same index.
    drop(caller.agent_exchange(b, link));
    reverse();
    forward();
    confirmed.try_recv().unwrap();
    assert_eq!(
        caller
            .list_messages(session, connection_id, 0)
            .unwrap()
            .len(),
        1
    );
    assert!(!caller.pre_turn_nudge_for(session).is_empty());
    assert!(!caller.pre_turn_nudge_for(session).is_empty());
    caller
        .pending_messages(session, connection_id, 0, "later")
        .unwrap();
    assert!(caller.pre_turn_nudge_for(session).is_empty());

    let late = reply();
    caller
        .close(ConnectionCaller::User, connection_id, "later", None)
        .unwrap();
    reverse();
    forward();
    assert_eq!(late.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    assert_eq!(
        caller
            .list_messages(session, connection_id, 0)
            .unwrap()
            .len(),
        1
    );
}
