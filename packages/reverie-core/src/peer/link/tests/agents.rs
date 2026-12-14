use super::*;
use crate::{
    ConnectionService,
    bridge_server::{Clock, SystemClock},
    connection::ConnectionPolicy,
    connection_repository::InMemoryConnectionRepository,
    connection_service::{
        DecisionBy, PeerScope, RegisteredSession, RequestOutcome, SessionAddress, WaitOutcome,
    },
    domain::AgentKind,
};
use reverie_peer::Viewer;

fn service(session: Uuid, name: &str) -> Arc<ConnectionService> {
    let service = Arc::new(ConnectionService::new(Arc::new(
        InMemoryConnectionRepository::new(),
    )));
    service
        .set_policy(ConnectionPolicy::AutoAllowWorkspace)
        .unwrap();
    service.register_session(registration(session, name));
    service
}

fn registration(session: Uuid, name: &str) -> RegisteredSession {
    RegisteredSession {
        session_id: session,
        secret: Uuid::new_v4().to_string(),
        address: SessionAddress {
            agent_kind: AgentKind::CodexCli,
            project_id: None,
            project_name: None,
            // The two machines can have identical workspace IDs.
            focus_id: Uuid::from_u128(1),
            focus_title: "General".into(),
            session_title: name.into(),
        },
    }
}

fn start(
    node: &Node,
    link: Link,
    bridge: Arc<ConnectionService>,
) -> (
    Arc<Viewer>,
    tokio::task::JoinHandle<Result<(), device_link::Error>>,
) {
    let viewer = Viewer::new(link.context().pairing(), link.context().peer());
    let owner = control::host(
        node.machine.id,
        Arc::new(control::Recorder::default()),
        Some(bridge),
    );
    let task = tokio::spawn(owner.serve(Arc::new(link), Some(viewer.clone()), "Desktop".into()));
    (viewer, task)
}
async fn until(mut ready: impl FnMut() -> bool) {
    timeout(Duration::from_secs(5), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("agent update deadline");
}

enum RouteChange {
    Restart,
    ReplaceRegistration,
}

#[tokio::test]
async fn i1_i6_i10_agent_consent_ordered_messages_and_runtime_restart() {
    conversation(RouteChange::Restart).await;
}

#[tokio::test]
async fn i1_i6_agent_registration_replacement_on_the_same_link() {
    conversation(RouteChange::ReplaceRegistration).await;
}

async fn conversation(change: RouteChange) {
    let (mut a, mut b, left, right) = pair(DeviceKind::Desktop).await;
    let session = Uuid::new_v4();
    let first = service(session, "A");
    let second = service(session, "B");
    let (va, ta) = start(&a, left, first.clone());
    let (vb, tb) = start(&b, right, second.clone());
    control::wait(&va, |v| v.workspace.is_some()).await;
    control::wait(&vb, |v| v.workspace.is_some()).await;
    let peers = || first.list_peers(session, PeerScope::Paired).unwrap();
    until(|| peers().len() == 1).await;
    for service in [&first, &second] {
        assert!(
            service
                .list_peers(session, PeerScope::Focus)
                .unwrap()
                .is_empty()
        );
    }
    let alias = peers()[0].session_id;
    assert_ne!(alias, session);
    let now = || SystemClock.now_iso8601();
    let RequestOutcome::Pending {
        connection_id: source,
        request_id,
    } = first
        .request_connection(
            session,
            alias,
            "Compare results",
            now(),
            SystemClock.iso8601_after(600_000),
        )
        .unwrap()
    else {
        panic!("destination approval required")
    };
    assert!(
        first
            .accept_request(request_id, DecisionBy::User, now())
            .is_err()
    );
    until(|| second.list_pending_requests().unwrap().len() == 1).await;
    assert!(first.list_pending_requests().unwrap().is_empty());
    let pending = second.list_pending_requests().unwrap().pop().unwrap();
    let target = second
        .accept_request(
            pending.pending_request.unwrap().request_id,
            DecisionBy::User,
            now(),
        )
        .unwrap();
    assert_ne!(source, target);
    let caller = first.clone();
    tokio::task::spawn_blocking(move || {
        assert_eq!(
            caller.wait_for_decision(request_id, Duration::from_secs(5)),
            WaitOutcome::Allowed {
                connection_id: source
            }
        );
        caller
            .send_message(session, source, "first", now())
            .unwrap();
    })
    .await
    .unwrap();
    assert_eq!(
        second.pending_messages(session, target, 0, now()).unwrap()[0].body,
        "first"
    );
    ta.abort();
    let _ = ta.await;
    let _ = timeout(Duration::from_secs(5), tb).await.unwrap();
    until(|| peers().is_empty()).await;
    let (left, right) = timeout(Duration::from_secs(10), async {
        tokio::join!(a.links.recv(), b.links.recv())
    })
    .await
    .unwrap();
    let id = left.as_ref().unwrap().context().pairing();
    let (_, ta) = start(&a, left.unwrap(), first.clone());
    let (_, tb) = start(&b, right.unwrap(), second.clone());
    until(|| {
        peers()
            .first()
            .is_some_and(|p| p.session_id == alias && p.open_connection_id == Some(source))
            && second
                .list_peers(session, PeerScope::Paired)
                .unwrap()
                .first()
                .is_some_and(|p| p.open_connection_id == Some(target))
    })
    .await;
    let other = second.clone();
    tokio::task::spawn_blocking(move || {
        other
            .send_message(session, target, "second", now())
            .unwrap()
    })
    .await
    .unwrap();
    let reply = first.pending_messages(session, source, 0, now()).unwrap();
    assert_eq!(
        (reply.len(), reply[0].sequence, reply[0].body.as_str()),
        (1, 2, "second")
    );
    for (service, local_id) in [(&first, source), (&second, target)] {
        let transcript = service.list_messages(session, local_id, 0).unwrap();
        assert_eq!(
            transcript
                .iter()
                .map(|m| (m.sequence, m.body.as_str()))
                .collect::<Vec<_>>(),
            [(1, "first"), (2, "second")]
        );
    }
    let (ta, tb) = match change {
        RouteChange::ReplaceRegistration => {
            // Keep both services, the stream and the session IDs. Only the
            // helper secret changes, and local authority must end immediately.
            second.register_session(registration(session, "B"));
            assert!(second.pending_messages(session, target, 0, now()).is_err());
            (ta, tb)
        }
        RouteChange::Restart => {
            ta.abort();
            let _ = ta.await;
            let _ = timeout(Duration::from_secs(5), tb).await.unwrap();
            let (left, right) = timeout(Duration::from_secs(10), async {
                tokio::join!(a.links.recv(), b.links.recv())
            })
            .await
            .unwrap();
            let (_, ta) = start(&a, left.unwrap(), first.clone());
            let (_, tb) = start(&b, right.unwrap(), service(session, "Restarted"));
            (ta, tb)
        }
    };
    until(|| peers().first().is_some_and(|p| p.session_id != alias)).await;
    assert!(peers()[0].open_connection_id.is_none());
    assert!(first.send_message(session, source, "stale", now()).is_err());
    a.node.remove(id).await.unwrap();
    let _ = timeout(Duration::from_secs(5), ta).await.unwrap();
    let _ = timeout(Duration::from_secs(5), tb).await.unwrap();
    until(|| peers().is_empty()).await;
    a.node.shutdown().await.unwrap();
    b.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn i6_queue_rechecks_grant_before_agent_delivery_even_if_route_is_still_registered() {
    let (a, b, _left, right) = pair(DeviceKind::Desktop).await;
    let session = Uuid::new_v4();
    let recipient = service(session, "Owner");
    let routes = super::super::agents::Routes::online(
        recipient.clone(),
        a.machine.id,
        "Viewer".into(),
        &right,
    )
    .await
    .unwrap();
    let worker = routes.worker();
    let epoch = Uuid::new_v4();
    let directory = |title: &str| reverie_peer::agents::Exchange {
        epoch,
        receiver: None,
        received: 0,
        reply_stored: false,
        next: None,
        directory: Some(vec![reverie_peer::agents::Registration {
            token: Uuid::new_v4(),
            agent: "codex_cli".into(),
            project: None,
            topic: "General".into(),
            title: title.into(),
        }]),
    };
    worker.deliver(directory("first")).await.unwrap();
    let peers = || recipient.list_peers(session, PeerScope::Paired).unwrap();
    let first = peers()[0].session_id;
    let next = directory("second");
    b.node.remove(right.context().pairing()).await.unwrap();
    assert!(worker.deliver(next).await.is_err());
    assert_eq!(peers()[0].session_id, first);
    drop(routes);
    until(|| peers().is_empty()).await;
    a.node.shutdown().await.unwrap();
    b.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn old_registration_and_cleanup_cannot_displace_a_new_route() {
    use super::super::agents::Routes;
    let (mut a, mut b, left, right) = pair(DeviceKind::Desktop).await;
    let recipient = service(Uuid::new_v4(), "Owner");
    let peer = a.machine.id;
    let old = Routes::online(recipient.clone(), peer, "first".into(), &right)
        .await
        .unwrap();
    left.context().disconnect();
    let (_outgoing, incoming) = timeout(Duration::from_secs(12), async {
        tokio::join!(a.links.recv(), b.links.recv())
    })
    .await
    .unwrap();
    let link = incoming.unwrap();
    let new = Routes::online(recipient.clone(), peer, "second".into(), &link)
        .await
        .unwrap();
    assert!(
        Routes::online(recipient.clone(), peer, "late".into(), &right)
            .await
            .is_err()
    );
    drop(old);
    recipient.agent_offline(peer, Uuid::from_bytes(*right.id().as_bytes()));
    assert!(
        recipient
            .agent_exchange(peer, Uuid::from_bytes(*link.id().as_bytes()))
            .is_some()
    );
    drop(new);
    a.node.shutdown().await.unwrap();
    b.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn i6_removal_orders_agent_messages_in_both_directions() {
    use super::super::agents::Routes;
    use reverie_peer::{
        agents::{Event, Exchange, Registration},
        link::{self, Kind},
    };
    use tokio::sync::Barrier;

    for accept_first in [false, true] {
        let (mut a, mut b, mut left, mut right) = pair(DeviceKind::Desktop).await;
        // Only the smaller peer can open the agent stream.
        if left.local() > right.local() {
            std::mem::swap(&mut a, &mut b);
            std::mem::swap(&mut left, &mut right);
        }
        let session = Uuid::new_v4();
        let recipient = service(session, "Local");
        let peer = a.machine.id;
        let connection = Uuid::from_bytes(*right.id().as_bytes());
        let routes = Routes::online(recipient.clone(), peer, "Remote".into(), &right)
            .await
            .unwrap();
        let mut worker = routes.worker();
        let exchange = || recipient.agent_exchange(peer, connection).unwrap();
        let epoch = Uuid::new_v4();
        let receiver = Some(exchange().epoch);
        worker
            .deliver(Exchange {
                epoch,
                receiver,
                received: 0,
                reply_stored: false,
                next: None,
                directory: Some(vec![Registration {
                    token: Uuid::new_v4(),
                    agent: "codex_cli".into(),
                    project: None,
                    topic: "General".into(),
                    title: "Remote".into(),
                }]),
            })
            .await
            .unwrap();
        let peers = || recipient.list_peers(session, PeerScope::Paired).unwrap();
        let RequestOutcome::Pending {
            connection_id,
            request_id,
        } = recipient
            .request_connection(
                session,
                peers()[0].session_id,
                "Review",
                SystemClock.now_iso8601(),
                SystemClock.iso8601_after(60_000),
            )
            .unwrap()
        else {
            panic!("expected a pending invitation")
        };
        assert!(
            matches!(exchange().next, Some((1, Event::Invite {offer, ..})) if offer == request_id)
        );
        let channel = Uuid::new_v4();
        let incoming = |index, event| Exchange {
            epoch,
            receiver,
            received: 1,
            reply_stored: false,
            directory: None,
            next: Some((index, event)),
        };
        worker
            .deliver(incoming(
                1,
                Event::Decision {
                    offer: request_id,
                    accepted: Some(channel),
                },
            ))
            .await
            .unwrap();
        assert_eq!(peers()[0].open_connection_id, Some(connection_id));

        let pause = Arc::new(Barrier::new(2));
        if accept_first {
            worker.after_accept = Some(pause.clone());
        } else {
            worker.before_accept = Some(pause.clone());
        }
        let mut stream = left.open(Kind::Agents).await.unwrap();
        let task = tokio::spawn(worker.run(right.accept().await.unwrap()));
        let message = incoming(
            2,
            Event::Message {
                channel,
                body: "Review ready".into(),
            },
        );
        stream
            .write(&link::agents(&message).unwrap())
            .await
            .unwrap();
        timeout(Duration::from_secs(5), pause.wait()).await.unwrap();
        let removal = timeout(
            Duration::from_secs(5),
            b.node.remove(right.context().pairing()),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(removal.durable, Outcome::Committed);
        // Keep the route registered so only the grant gate can reject delivery.
        assert_eq!(peers()[0].open_connection_id, Some(connection_id));
        let messages = || recipient.list_messages(session, connection_id, 0).unwrap();
        assert!(messages().is_empty());
        timeout(Duration::from_secs(5), pause.wait()).await.unwrap();
        let result = timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            result,
            Err(device_link::Error::Retired | device_link::Error::Offline)
        ));
        let transcript = messages();
        assert_eq!(transcript.len(), usize::from(accept_first));
        if accept_first {
            assert_eq!(transcript[0].body, "Review ready");
            assert_eq!(transcript[0].sequence, 1);
        }
        let reply = exchange();
        assert_eq!(reply.received, if accept_first { 2 } else { 1 });
        assert_eq!(reply.reply_stored, accept_first);
        drop(routes);
        until(|| peers().is_empty()).await;
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
    }
}
