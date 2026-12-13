//! Exercise the actual identity and projection boundary without SSH access,
//! a desktop, an OS credential, or a network listener.
use super::*;
use crate::{InMemoryWorkspaceRepository, Project, Workspace, peer_endpoint};
use reverie_peer::{
    Run,
    terminal::{TerminalAction, TerminalRequest},
    wire::generate_key,
};

#[derive(Default)]
struct Fixture(Mutex<Vec<Saved>>);
impl Roster for Fixture {
    fn save(&self, devices: &[Saved]) -> io::Result<()> {
        *self.0.lock().unwrap() = devices.to_vec();
        Ok(())
    }
}
struct Echo(Vec<Vec<u8>>);
impl Terminal for Echo {
    fn apply(&mut self, action: TerminalAction) -> anyhow::Result<Option<Vec<u8>>> {
        match action {
            TerminalAction::Input { input } => self.0.push(input.into_bytes()),
            TerminalAction::History { .. } => return Ok(Some(vec![2; 72_000])),
            _ => anyhow::bail!("unexpected action"),
        }
        Ok(None)
    }
    fn drain(&mut self) -> anyhow::Result<Vec<Vec<u8>>> {
        Ok(std::mem::take(&mut self.0))
    }
}
impl Controller for Fixture {
    fn attach(&self, _: Run, _: u16, _: u16) -> Option<Box<dyn Terminal>> {
        Some(Box::new(Echo(vec![vec![1, 0, 0, 0, 0, 2]])))
    }
    fn describe(&self, connection: Uuid, _: &WorkspaceSnapshot) -> Control {
        Control {
            connection,
            targets: vec![],
            runs: vec![],
            resumes: vec![],
            unavailable: vec![],
            approvals: vec![],
        }
    }
    fn handle(&self, _: Permit<'_>, _: Uuid, _: Option<Action>) -> Receipt {
        panic!("unexpected command")
    }
}
fn computer(name: &str) -> Network {
    let repo = Arc::new(InMemoryWorkspaceRepository::new());
    repo.ensure_seeded(&Workspace::new(name, "General"))
        .unwrap();
    repo.upsert_project(&Project::new(name, "fixture".into()))
        .unwrap();
    Network(Arc::new(Hub {
        bridge: Some(Arc::new(crate::ConnectionService::new(Arc::new(
            crate::connection_repository::InMemoryConnectionRepository::new(),
        )))),
        identity: Identity {
            id: Uuid::new_v4(),
            name: name.into(),
            version: "1".into(),
            private_key: generate_key().unwrap(),
            dev: true,
        },
        repo,
        controller: Arc::new(Fixture::default()),
        roster: Arc::new(Fixture::default()),
        state: Mutex::default(),
    }))
}

#[test]
fn listener_recovers_on_idle_poll_and_after_a_relay_disconnects() {
    let network = computer("Owner");
    let locator = Uuid::new_v4();
    let endpoint = Endpoint::bind(locator).unwrap();
    network.0.state.lock().unwrap().error = Some("old failure");
    assert!(network.0.poll_listener(&endpoint).is_none());
    assert!(network.state().error.is_none());

    drop(peer_endpoint::connect(locator).unwrap());
    drop(network.0.poll_listener(&endpoint));
    assert!(network.state().error.is_none());
    let _client = peer_endpoint::connect(locator).unwrap();
    network.0.state.lock().unwrap().error = Some("old failure");
    until(|| network.0.poll_listener(&endpoint).is_some());
    assert!(network.state().error.is_none());
}

fn link(a: &Network, b: &Network, dial: Dial) -> thread::JoinHandle<io::Result<()>> {
    let locator = Uuid::new_v4();
    let endpoint = Endpoint::bind(locator).unwrap();
    let client = peer_endpoint::connect(locator).unwrap();
    let server = endpoint.accept().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let a = a.0.clone();
    let b = b.0.clone();
    thread::spawn(move || {
        let _ = b.incoming(server);
    });
    thread::spawn(move || {
        let channel = Channel::open(client, &a.identity.private_key, true)?;
        a.outgoing(channel, &dial)
    })
}

fn until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn incoming_request_cannot_replace_another_pairing() {
    let a = computer("A");
    let b = computer("B");
    let hello = b.0.hello(Uuid::new_v4(), true);
    assert!(a.pair("-invalid".into()).is_err());
    assert!(a.0.claim(&hello, [1; 32]).is_ok());
    assert!(a.0.claim(&hello, [2; 32]).is_err());
    assert!(a.pair("pc".into()).is_err());
    a.cancel();
    assert!(a.0.claim(&hello, [1; 32]).is_err());
    a.pair("pc".into()).unwrap();
    assert!(a.pair("second".into()).is_err());
}

fn paired() -> (Network, Network, thread::JoinHandle<io::Result<()>>) {
    let a = computer("A");
    let b = computer("B");
    a.pair("fixture".into()).unwrap();
    let token = a.0.state.lock().unwrap().pending.as_ref().unwrap().token;
    let link_task = link(&a, &b, Dial::Pair(token));
    let code = |n: &Network| match n.state().pairing {
        Some(pairing::Setup::Confirm { code, .. }) => Some(code),
        _ => None,
    };
    until(|| code(&a).is_some() && code(&b).is_some());
    assert!(matches!(
        b.state().pairing,
        Some(pairing::Setup::Confirm { incoming: true, .. })
    ));
    let digits = code(&a).unwrap();
    assert_eq!(Some(digits.clone()), code(&b));
    assert!(a.approve("incorrect").is_err());
    a.approve(&digits).unwrap();
    assert!(a.state().devices.is_empty() && b.state().devices.is_empty());
    b.approve(&digits).unwrap();
    let sees = |n: &Network, name: &str| {
        n.state()
            .devices
            .first()
            .and_then(|d| d.view.workspace.as_ref())
            .is_some_and(|w| w.projects.len() == 1 && w.projects[0].name == name)
    };
    until(|| sees(&a, "B") && sees(&b, "A"));
    (a, b, link_task)
}

#[test]
fn terminal_replies_cross_both_directions_and_stale_input_cannot_be_replayed() {
    use TerminalAction::*;
    let (a, b, task) = paired();
    for (viewer, owner) in [(&a, &b), (&b, &a)] {
        let owner = owner.0.identity.id;
        let connection = viewer.0.state.lock().unwrap().peers[&owner].active.unwrap();
        let run = Run {
            session_id: Uuid::new_v4(),
            terminal_id: Uuid::new_v4(),
        };
        let send = |attachment, sequence, action| {
            viewer
                .terminal(TerminalRequest {
                    owner,
                    connection,
                    run,
                    attachment,
                    sequence,
                    action,
                })
                .unwrap()
                .wait()
        };
        let key = Uuid::new_v4();
        let attach = || Attach { cols: 80, rows: 24 };
        assert_eq!(send(key, 0, attach()).unwrap()[4..], [1, 0, 0, 0, 0, 2]);
        let band = send(
            key,
            1,
            History {
                start_id: 0,
                count: 100,
                generation: 0,
            },
        )
        .unwrap();
        assert_eq!(band[4..], vec![2; 72_000]);
        let input = || Input {
            input: "hello".into(),
        };
        assert_eq!(&send(key, 2, input()).unwrap()[4..], b"hello");
        assert!(send(key, 2, input()).is_err());
        let next = Uuid::new_v4();
        send(next, 0, attach()).unwrap();
        assert!(send(key, 3, input()).is_err());
        assert!(send(next, 1, Poll).unwrap().is_empty());
        viewer.suspend_viewer();
        // The suspended WebView cannot be relied on to send Release.
        // Its next sequence would still work if the host kept the lease.
        assert!(send(next, 2, input()).is_err());
        let fresh = Uuid::new_v4();
        send(fresh, 0, attach()).unwrap();
        send(fresh, 1, Release).unwrap();
        assert!(send(fresh, 2, input()).is_err());
    }
    b.remove(a.0.identity.id).unwrap();
    let _ = task.join().unwrap();
}

#[test]
fn both_approvals_are_required_and_removed_keys_cannot_resume() {
    let (a, b, link_task) = paired();
    let saved = a.0.state.lock().unwrap().records().pop().unwrap();
    b.remove(a.0.identity.id).unwrap();
    let _ = link_task.join().unwrap();
    assert_eq!(
        link(&a, &b, Dial::Resume(saved))
            .join()
            .unwrap()
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(b.state().devices.is_empty());
}

#[test]
fn paired_agents_require_destination_consent_and_survive_link_loss_only() {
    use crate::{
        bridge_server::{Clock, SystemClock},
        connection::ConnectionPolicy,
        connection_service::{
            DecisionBy, PeerScope, RegisteredSession, RequestOutcome, SessionAddress, WaitOutcome,
        },
        domain::AgentKind,
    };
    let (a, b, task) = paired();
    let mac = a.0.bridge.as_ref().unwrap();
    let win = b.0.bridge.as_ref().unwrap();
    // Even a cloned workspace can have the same session IDs on both devices.
    let session = Uuid::new_v4();
    let focus_id = Uuid::new_v4();
    let registration = |name: &str| RegisteredSession {
        session_id: session,
        secret: Uuid::new_v4().to_string(),
        address: SessionAddress {
            agent_kind: AgentKind::CodexCli,
            project_id: None,
            project_name: None,
            focus_id,
            focus_title: "General".into(),
            session_title: name.into(),
        },
    };
    mac.set_policy(ConnectionPolicy::AutoAllowWorkspace)
        .unwrap();
    win.set_policy(ConnectionPolicy::AutoAllowWorkspace)
        .unwrap();
    mac.register_session(registration("Mac"));
    win.register_session(registration("Windows"));
    let peers = || mac.list_peers(session, PeerScope::Paired).unwrap();
    until(|| peers().len() == 1);
    assert!(
        mac.list_peers(session, PeerScope::Focus)
            .unwrap()
            .is_empty()
    );
    let alias = peers()[0].session_id;
    assert_ne!(session, alias);
    let now = || SystemClock.now_iso8601();
    let RequestOutcome::Pending {
        connection_id: source,
        request_id,
    } = mac
        .request_connection(
            session,
            alias,
            "Compare builds",
            now(),
            SystemClock.iso8601_after(600_000),
        )
        .unwrap()
    else {
        panic!("Remote requests always require approval")
    };
    assert!(mac.list_pending_requests().unwrap().is_empty());
    assert!(
        mac.accept_request(request_id, DecisionBy::User, now())
            .is_err()
    );
    until(|| win.list_pending_requests().unwrap().len() == 1);
    let incoming = win.list_pending_requests().unwrap().pop().unwrap();
    let target = win
        .accept_request(
            incoming.pending_request.unwrap().request_id,
            DecisionBy::User,
            now(),
        )
        .unwrap();
    assert_ne!(source, target);
    assert_eq!(
        mac.wait_for_decision(request_id, Duration::from_secs(5)),
        WaitOutcome::Allowed {
            connection_id: source
        }
    );
    mac.send_message(session, source, "Ready?", now()).unwrap();
    assert_eq!(
        win.pending_messages(session, target, 0, now()).unwrap()[0].body,
        "Ready?"
    );

    let saved = a.0.state.lock().unwrap().records().pop().unwrap();
    a.0.state
        .lock()
        .unwrap()
        .peers
        .get_mut(&b.0.identity.id)
        .unwrap()
        .active = None;
    let _ = task.join().unwrap();
    until(|| {
        b.0.state.lock().unwrap().peers[&a.0.identity.id]
            .active
            .is_none()
    });
    assert!(peers().is_empty());
    let resumed = link(&a, &b, Dial::Resume(saved));
    until(|| {
        !peers().is_empty()
            && !win
                .list_peers(session, PeerScope::Paired)
                .unwrap()
                .is_empty()
    });
    assert_eq!(peers()[0].open_connection_id, Some(source));
    win.send_message(session, target, "Ready", now()).unwrap();
    let reply = mac.pending_messages(session, source, 0, now()).unwrap();
    assert_eq!(
        (reply.len(), reply[0].sequence, reply[0].body.as_str()),
        (1, 2, "Ready")
    );
    for (svc, id) in [(mac, source), (win, target)] {
        assert_eq!(svc.list_messages(session, id, 0).unwrap().len(), 2);
    }
    win.register_session(registration("Replacement"));
    assert!(win.pending_messages(session, target, 0, now()).is_err());
    until(|| peers().first().is_some_and(|p| p.session_id != alias));
    assert!(mac.send_message(session, source, "Stale", now()).is_err());
    b.remove(a.0.identity.id).unwrap();
    let _ = resumed.join().unwrap();
}
