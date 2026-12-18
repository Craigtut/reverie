use super::*;
use crate::connection_repository::InMemoryConnectionRepository;
use uuid::Uuid;

fn session_id(byte: u8) -> SessionId {
    Uuid::from_bytes([byte; 16])
}

fn focus_id(byte: u8) -> FocusId {
    Uuid::from_bytes([byte; 16])
}

fn project_id(byte: u8) -> ProjectId {
    Uuid::from_bytes([byte; 16])
}

fn address(
    kind: AgentKind,
    project: Option<(ProjectId, &str)>,
    focus: (FocusId, &str),
    title: &str,
) -> SessionAddress {
    SessionAddress {
        agent_kind: kind,
        project_id: project.map(|(id, _)| id),
        project_name: project.map(|(_, name)| name.to_owned()),
        focus_id: focus.0,
        focus_title: focus.1.to_owned(),
        session_title: title.to_owned(),
    }
}

fn service() -> Arc<ConnectionService> {
    let service = Arc::new(ConnectionService::new(Arc::new(
        InMemoryConnectionRepository::new(),
    )));
    service.set_policy(ConnectionPolicy::AlwaysAsk).unwrap();
    service
}

fn register(svc: &ConnectionService, id: SessionId, address: SessionAddress) {
    svc.register_session(RegisteredSession {
        session_id: id,
        secret: format!("secret-for-{id}"),
        address,
    });
}

#[test]
fn register_and_authenticate_round_trip() {
    let svc = service();
    let addr = address(
        AgentKind::ClaudeCode,
        None,
        (focus_id(0x10), "General"),
        "Claude",
    );
    register(&svc, session_id(0x01), addr.clone());

    let got = svc
        .authenticate(
            session_id(0x01),
            "secret-for-01010101-0101-0101-0101-010101010101",
        )
        .expect("authenticates with the registered secret");
    assert_eq!(got, addr);
}

#[test]
fn authenticate_rejects_wrong_secret_and_unknown_session() {
    let svc = service();
    register(
        &svc,
        session_id(0x01),
        address(
            AgentKind::ClaudeCode,
            None,
            (focus_id(0x10), "General"),
            "C",
        ),
    );
    assert!(svc.authenticate(session_id(0x01), "wrong").is_err());
    assert!(svc.authenticate(session_id(0x02), "anything").is_err());
}

#[test]
fn list_peers_excludes_caller_and_respects_scope() {
    let svc = service();
    let project = project_id(0xA0);
    let focus_a = focus_id(0x10);
    let focus_b = focus_id(0x11);

    register(
        &svc,
        session_id(0x01),
        address(
            AgentKind::ClaudeCode,
            Some((project, "Reverie")),
            (focus_a, "Design"),
            "Claude",
        ),
    );
    register(
        &svc,
        session_id(0x02),
        address(
            AgentKind::CortexCode,
            Some((project, "Reverie")),
            (focus_a, "Design"),
            "Cortex",
        ),
    );
    register(
        &svc,
        session_id(0x03),
        address(
            AgentKind::CodexCli,
            Some((project, "Reverie")),
            (focus_b, "Backend"),
            "Codex",
        ),
    );
    register(
        &svc,
        session_id(0x04),
        address(
            AgentKind::ClaudeCode,
            None,
            (focus_id(0x20), "Sketchpad"),
            "Claude scratch",
        ),
    );

    // Focus scope: only same-focus peer (Cortex in focus_a).
    let focus_peers = svc.list_peers(session_id(0x01), PeerScope::Focus).unwrap();
    let ids: Vec<_> = focus_peers.iter().map(|p| p.session_id).collect();
    assert_eq!(ids, vec![session_id(0x02)]);

    // Project scope: same project peers (Cortex, Codex).
    let project_peers = svc
        .list_peers(session_id(0x01), PeerScope::Project)
        .unwrap();
    let mut ids: Vec<_> = project_peers.iter().map(|p| p.session_id).collect();
    ids.sort();
    let mut expected = vec![session_id(0x02), session_id(0x03)];
    expected.sort();
    assert_eq!(ids, expected);

    // Workspace scope: everyone except caller.
    let workspace = svc
        .list_peers(session_id(0x01), PeerScope::Workspace)
        .unwrap();
    assert_eq!(workspace.len(), 3);
}

#[test]
fn list_peers_annotates_open_connections() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );

    let conn_id = svc
        .user_open(session_id(0x01), session_id(0x02), "test", "t0")
        .unwrap();

    let peers = svc.list_peers(session_id(0x01), PeerScope::Focus).unwrap();
    assert_eq!(peers[0].open_connection_id, Some(conn_id));
}

#[test]
fn evaluate_policy_for_each_level() {
    let svc = service();
    let a = address(
        AgentKind::ClaudeCode,
        Some((project_id(0xA0), "P")),
        (focus_id(0x10), "F"),
        "A",
    );
    let same_focus = address(
        AgentKind::CortexCode,
        Some((project_id(0xA0), "P")),
        (focus_id(0x10), "F"),
        "B",
    );
    let cross_focus_same_project = address(
        AgentKind::CortexCode,
        Some((project_id(0xA0), "P")),
        (focus_id(0x11), "G"),
        "B",
    );
    let cross_project = address(
        AgentKind::CortexCode,
        Some((project_id(0xB0), "Q")),
        (focus_id(0x12), "H"),
        "B",
    );

    svc.set_policy(ConnectionPolicy::AlwaysAsk).unwrap();
    assert_eq!(
        svc.evaluate_policy(&a, &same_focus),
        PolicyDecision::RequireDecision
    );

    svc.set_policy(ConnectionPolicy::AutoAllowFocus).unwrap();
    assert_eq!(svc.evaluate_policy(&a, &same_focus), PolicyDecision::Allow);
    assert_eq!(
        svc.evaluate_policy(&a, &cross_focus_same_project),
        PolicyDecision::RequireDecision
    );
    assert_eq!(
        svc.evaluate_policy(&a, &cross_project),
        PolicyDecision::RequireDecision
    );

    svc.set_policy(ConnectionPolicy::AutoAllowProject).unwrap();
    assert_eq!(svc.evaluate_policy(&a, &same_focus), PolicyDecision::Allow);
    assert_eq!(
        svc.evaluate_policy(&a, &cross_focus_same_project),
        PolicyDecision::Allow
    );
    assert_eq!(
        svc.evaluate_policy(&a, &cross_project),
        PolicyDecision::RequireDecision
    );

    svc.set_policy(ConnectionPolicy::AutoAllowWorkspace)
        .unwrap();
    assert_eq!(svc.evaluate_policy(&a, &same_focus), PolicyDecision::Allow);
    assert_eq!(
        svc.evaluate_policy(&a, &cross_focus_same_project),
        PolicyDecision::Allow
    );
    assert_eq!(
        svc.evaluate_policy(&a, &cross_project),
        PolicyDecision::Allow
    );
}

#[test]
fn project_policy_treats_general_as_its_own_project() {
    let svc = service();
    let in_project = address(
        AgentKind::ClaudeCode,
        Some((project_id(0xA0), "P")),
        (focus_id(0x10), "F"),
        "A",
    );
    let in_general = address(AgentKind::CortexCode, None, (focus_id(0x20), "G"), "B");
    for policy in [
        ConnectionPolicy::AutoAllowFocus,
        ConnectionPolicy::AutoAllowProject,
    ] {
        svc.set_policy(policy).unwrap();
        assert_eq!(
            svc.evaluate_policy(&in_project, &in_general),
            PolicyDecision::RequireDecision,
            "policy {policy:?} must still require decision across project boundary"
        );
    }

    // Two sessions both in General are NOT cross-project: project_id
    // equals project_id (None == None).
    let other_general = address(AgentKind::CortexCode, None, (focus_id(0x21), "G2"), "C");
    svc.set_policy(ConnectionPolicy::AutoAllowProject).unwrap();
    assert_eq!(
        svc.evaluate_policy(&in_general, &other_general),
        PolicyDecision::Allow,
    );
}

#[test]
fn evaluate_policy_with_lets_caller_supply_focus_level_override() {
    let svc = service();
    let a = address(
        AgentKind::ClaudeCode,
        Some((project_id(0xA0), "P")),
        (focus_id(0x10), "F"),
        "A",
    );
    let cross_focus_same_project = address(
        AgentKind::CortexCode,
        Some((project_id(0xA0), "P")),
        (focus_id(0x11), "G"),
        "B",
    );

    // Workspace default: AlwaysAsk
    svc.set_policy(ConnectionPolicy::AlwaysAsk).unwrap();
    assert_eq!(
        svc.evaluate_policy(&a, &cross_focus_same_project),
        PolicyDecision::RequireDecision,
    );
    // But the caller can supply an effective policy from a focus-level
    // override, which still respects the cross-project hard rule.
    assert_eq!(
        svc.evaluate_policy_with(
            ConnectionPolicy::AutoAllowProject,
            &a,
            &cross_focus_same_project,
        ),
        PolicyDecision::Allow,
    );
}

#[test]
fn request_connection_pends_under_always_ask() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );

    let outcome = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap();
    match outcome {
        RequestOutcome::Pending {
            connection_id,
            request_id,
        } => {
            let conn = svc.get_connection(connection_id).unwrap().unwrap();
            assert_eq!(conn.status, ConnectionStatus::Requested);
            let poll = svc.poll_decision(request_id);
            assert!(poll.is_none(), "still waiting");
        }
        other => panic!("expected Pending, got {other:?}"),
    }
}

#[test]
fn observer_is_notified_on_request_then_accept() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );

    let events: Arc<Mutex<Vec<ConnectionEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    svc.set_observer(Arc::new(move |event| {
        sink.lock().expect("sink").push(event)
    }));

    // A new agent request fires RequestsChanged. This is the emit that was
    // missing: without it the accept/deny banner never appeared.
    let request_id = match svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    {
        RequestOutcome::Pending { request_id, .. } => request_id,
        other => panic!("expected Pending, got {other:?}"),
    };
    assert_eq!(
        events.lock().unwrap().as_slice(),
        &[ConnectionEvent::RequestsChanged],
    );

    // Accepting opens the connection (StateChanged) and clears the banner
    // (RequestsChanged).
    svc.accept_request(request_id, DecisionBy::User, "t1")
        .unwrap();
    let seen = events.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "request + accept = three events: {seen:?}");
    assert!(matches!(seen[1], ConnectionEvent::StateChanged { .. }));
    assert_eq!(seen[2], ConnectionEvent::RequestsChanged);
}

#[test]
fn observer_is_notified_on_deny() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );

    let request_id = match svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    {
        RequestOutcome::Pending { request_id, .. } => request_id,
        other => panic!("expected Pending, got {other:?}"),
    };

    let events: Arc<Mutex<Vec<ConnectionEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    svc.set_observer(Arc::new(move |event| {
        sink.lock().expect("sink").push(event)
    }));

    svc.deny_request(request_id, DecisionBy::User, "t1", None)
        .unwrap();
    let seen = events.lock().unwrap().clone();
    assert!(matches!(seen[0], ConnectionEvent::StateChanged { .. }));
    assert_eq!(seen[1], ConnectionEvent::RequestsChanged);
    assert_eq!(seen.len(), 2, "deny = two events: {seen:?}");
}

#[test]
fn observer_is_notified_on_auto_allow() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );
    svc.set_policy(ConnectionPolicy::AutoAllowFocus).unwrap();

    let events: Arc<Mutex<Vec<ConnectionEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    svc.set_observer(Arc::new(move |event| {
        sink.lock().expect("sink").push(event)
    }));

    // Auto-allow opens the connection directly: no banner, but a state
    // change so the dashboard chip/panel updates live.
    svc.request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap();
    let seen = events.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "auto-allow = one event: {seen:?}");
    assert!(matches!(seen[0], ConnectionEvent::StateChanged { .. }));
}

// Simulate an app restart: a fresh service over the same durable repo, so
// it starts with an empty in-memory pending map but inherits the persisted
// connections. `register` re-registers the (stable) sessions, as the desktop
// does on relaunch.
fn restart_over(repo: &Arc<dyn ConnectionRepository>, focus: FocusId) -> ConnectionService {
    let svc = ConnectionService::new(repo.clone());
    svc.set_policy(ConnectionPolicy::AlwaysAsk).unwrap();
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );
    svc
}

#[test]
fn request_connection_retires_orphan_so_auto_allow_applies_after_restart() {
    let repo: Arc<dyn ConnectionRepository> = Arc::new(InMemoryConnectionRepository::new());
    let focus = focus_id(0x10);

    // Process 1, AlwaysAsk: the request pends and persists.
    let svc1 = restart_over(&repo, focus);
    let orphan_id = match svc1
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    {
        RequestOutcome::Pending { connection_id, .. } => connection_id,
        other => panic!("expected Pending, got {other:?}"),
    };

    // Process 2 (fresh in-memory map), now with auto-allow on. The orphan
    // from process 1 must not mask the policy.
    let svc2 = restart_over(&repo, focus);
    svc2.set_policy(ConnectionPolicy::AutoAllowFocus).unwrap();
    let outcome = svc2
        .request_connection(session_id(0x01), session_id(0x02), "r2", "t1", "t11")
        .unwrap();
    assert!(
        matches!(outcome, RequestOutcome::Allowed { .. }),
        "auto-allow should apply once the orphan is retired, got {outcome:?}",
    );

    // The orphan was retired, not left dangling as Requested.
    let orphan = repo.get_connection(orphan_id).unwrap().unwrap();
    assert_eq!(orphan.status, ConnectionStatus::Denied);
}

#[test]
fn request_connection_after_restart_creates_a_fresh_live_request() {
    let repo: Arc<dyn ConnectionRepository> = Arc::new(InMemoryConnectionRepository::new());
    let focus = focus_id(0x10);

    let svc1 = restart_over(&repo, focus);
    let orphan_request_id = match svc1
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    {
        RequestOutcome::Pending { request_id, .. } => request_id,
        other => panic!("expected Pending, got {other:?}"),
    };

    // Re-request under AlwaysAsk after "restart": a fresh, live request,
    // not the dead orphan id. This is what fixes the agent-visible bug where
    // wait_for_decision answered Unknown on a re-issued request.
    let svc2 = restart_over(&repo, focus);
    let request_id = match svc2
        .request_connection(session_id(0x01), session_id(0x02), "r2", "t1", "t11")
        .unwrap()
    {
        RequestOutcome::Pending { request_id, .. } => request_id,
        other => panic!("expected Pending, got {other:?}"),
    };
    assert_ne!(
        request_id, orphan_request_id,
        "re-request must mint a fresh request id, not reuse the orphan",
    );
    // The fresh request is live: pollable and listed for the banner.
    assert!(
        svc2.poll_decision(request_id).is_none(),
        "fresh request waits"
    );
    assert_eq!(svc2.list_pending_requests().unwrap().len(), 1);
}

#[test]
fn request_connection_auto_allows_under_matching_policy() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );
    svc.set_policy(ConnectionPolicy::AutoAllowFocus).unwrap();

    let outcome = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap();
    let conn_id = match outcome {
        RequestOutcome::Allowed { connection_id } => connection_id,
        other => panic!("expected Allowed, got {other:?}"),
    };
    let conn = svc.get_connection(conn_id).unwrap().unwrap();
    assert!(conn.is_open());
}

#[test]
fn request_connection_deduplicates_against_open_pair() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "Claude"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "Cortex"),
    );
    let first = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();

    let outcome = svc
        .request_connection(session_id(0x01), session_id(0x02), "r2", "t1", "t11")
        .unwrap();
    assert_eq!(
        outcome,
        RequestOutcome::AlreadyOpen {
            connection_id: first
        }
    );
}

#[test]
fn request_connection_returns_existing_pending_for_same_pair() {
    // Phase-7 review fix: a second request_connection call before the
    // first decides must return the existing Pending rather than stack
    // a duplicate request.
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    let first = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap();
    let (conn_id, request_id) = match first {
        RequestOutcome::Pending {
            connection_id,
            request_id,
        } => (connection_id, request_id),
        other => panic!("expected Pending, got {other:?}"),
    };

    let second = svc
        .request_connection(session_id(0x01), session_id(0x02), "r-again", "t1", "t11")
        .unwrap();
    match second {
        RequestOutcome::Pending {
            connection_id,
            request_id: second_request_id,
        } => {
            assert_eq!(connection_id, conn_id, "same connection record returned");
            assert_eq!(
                second_request_id, request_id,
                "same request id returned, no duplicate registered"
            );
        }
        other => panic!("expected Pending dedupe, got {other:?}"),
    }
    assert_eq!(svc.list_pending_requests().unwrap().len(), 1);
}

#[test]
fn list_messages_does_not_stamp_delivery() {
    // Phase-7 review fix: a UI panel reading the transcript must not
    // consume the agent-facing delivery signal.
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    let conn = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();
    svc.send_message(session_id(0x01), conn, "hello", "t1")
        .unwrap();
    let transcript = svc.list_messages(session_id(0x01), conn, 0).unwrap();
    assert_eq!(transcript.len(), 1);
    assert!(
        transcript[0].delivered_at.is_none(),
        "list_messages must not stamp delivered_at"
    );
    let inbound = svc
        .pending_messages(session_id(0x02), conn, 0, "t2")
        .unwrap();
    assert_eq!(inbound.len(), 1);
    assert_eq!(inbound[0].delivered_at.as_deref(), Some("t2"));
}

#[test]
fn request_connection_rejects_self_request() {
    let svc = service();
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus_id(0x10), "F"), "C"),
    );
    let err = svc
        .request_connection(session_id(0x01), session_id(0x01), "r", "t0", "t10")
        .unwrap_err();
    assert!(err.to_string().contains("own session"));
}

#[test]
fn accept_then_wait_unblocks_immediately() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    let RequestOutcome::Pending {
        request_id,
        connection_id,
    } = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    else {
        panic!("expected pending");
    };

    svc.accept_request(request_id, DecisionBy::User, "t1")
        .unwrap();

    let outcome = svc.wait_for_decision(request_id, Duration::from_millis(50));
    assert_eq!(outcome, WaitOutcome::Allowed { connection_id });
}

#[test]
fn waiter_unblocks_when_decision_arrives_concurrently() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    let RequestOutcome::Pending {
        request_id,
        connection_id,
    } = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    else {
        panic!("expected pending");
    };

    let waiter = {
        let svc = Arc::clone(&svc);
        std::thread::spawn(move || svc.wait_for_decision(request_id, Duration::from_secs(2)))
    };
    // Give the waiter a moment to settle into wait_timeout.
    std::thread::sleep(Duration::from_millis(50));
    svc.accept_request(request_id, DecisionBy::User, "t1")
        .unwrap();

    let outcome = waiter.join().expect("waiter thread");
    assert_eq!(outcome, WaitOutcome::Allowed { connection_id });
}

#[test]
fn waiter_times_out_when_no_decision_arrives() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    let RequestOutcome::Pending { request_id, .. } = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    else {
        panic!("expected pending");
    };

    let outcome = svc.wait_for_decision(request_id, Duration::from_millis(50));
    assert_eq!(outcome, WaitOutcome::Timeout);

    // Poll afterwards still shows pending; not yet decided.
    assert!(svc.poll_decision(request_id).is_none());
}

#[test]
fn deny_marks_connection_denied_and_unblocks_waiters() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    let RequestOutcome::Pending {
        request_id,
        connection_id,
    } = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    else {
        panic!("expected pending");
    };

    svc.deny_request(request_id, DecisionBy::User, "t1", Some("not now".into()))
        .unwrap();

    let conn = svc.get_connection(connection_id).unwrap().unwrap();
    assert_eq!(conn.status, ConnectionStatus::Denied);
    assert_eq!(conn.reason_closed.as_deref(), Some("not now"));

    let outcome = svc.wait_for_decision(request_id, Duration::from_millis(10));
    assert_eq!(outcome, WaitOutcome::Denied);
}

#[test]
fn double_accept_is_rejected() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    let RequestOutcome::Pending { request_id, .. } = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    else {
        panic!("expected pending");
    };

    svc.accept_request(request_id, DecisionBy::User, "t1")
        .unwrap();
    let err = svc
        .accept_request(request_id, DecisionBy::User, "t2")
        .unwrap_err();
    assert!(err.to_string().contains("already been decided"));
}

#[test]
fn send_and_receive_message_round_trip() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    let conn = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();

    let m1 = svc
        .send_message(session_id(0x01), conn, "hello", "t1")
        .unwrap();
    let m2 = svc
        .send_message(session_id(0x02), conn, "hi back", "t2")
        .unwrap();
    assert_ne!(m1, m2);

    // 0x02 receives only the message addressed to 0x02.
    let inbound_to_two = svc
        .pending_messages(session_id(0x02), conn, 0, "t3")
        .unwrap();
    assert_eq!(inbound_to_two.len(), 1);
    assert_eq!(inbound_to_two[0].body, "hello");
    assert_eq!(inbound_to_two[0].delivered_at.as_deref(), Some("t3"));

    // 0x01 receives the reply.
    let inbound_to_one = svc
        .pending_messages(session_id(0x01), conn, 0, "t4")
        .unwrap();
    assert_eq!(inbound_to_one.len(), 1);
    assert_eq!(inbound_to_one[0].body, "hi back");
}

#[test]
fn pending_messages_with_since_skips_already_seen() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    let conn = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();
    svc.send_message(session_id(0x01), conn, "one", "t1")
        .unwrap();
    svc.send_message(session_id(0x01), conn, "two", "t2")
        .unwrap();

    let first_batch = svc
        .pending_messages(session_id(0x02), conn, 0, "t3")
        .unwrap();
    assert_eq!(first_batch.len(), 2);
    let last_seen = first_batch.last().unwrap().sequence;

    let second_batch = svc
        .pending_messages(session_id(0x02), conn, last_seen, "t4")
        .unwrap();
    assert!(second_batch.is_empty());

    svc.send_message(session_id(0x01), conn, "three", "t5")
        .unwrap();
    let third_batch = svc
        .pending_messages(session_id(0x02), conn, last_seen, "t6")
        .unwrap();
    assert_eq!(third_batch.len(), 1);
    assert_eq!(third_batch[0].body, "three");
}

#[test]
fn send_message_rejects_non_participant() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    register(
        &svc,
        session_id(0x03),
        address(AgentKind::CodexCli, None, (focus, "F"), "Y"),
    );
    let conn = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();
    let err = svc
        .send_message(session_id(0x03), conn, "intrude", "t1")
        .unwrap_err();
    assert!(err.to_string().contains("not a participant"));
}

#[test]
fn send_message_rejects_closed_connection() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    let conn = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();
    svc.close(ConnectionCaller::User, conn, "t1", None).unwrap();

    let err = svc
        .send_message(session_id(0x01), conn, "hi", "t2")
        .unwrap_err();
    assert!(err.to_string().contains("Closed"));
}

#[test]
fn close_records_session_ended_for_participant_termination() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    let conn = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();

    svc.close(
        ConnectionCaller::SessionEnded(session_id(0x02)),
        conn,
        "t1",
        None,
    )
    .unwrap();

    let record = svc.get_connection(conn).unwrap().unwrap();
    assert_eq!(record.status, ConnectionStatus::Closed);
    assert!(matches!(
        record.closed_by,
        Some(ConnectionClosedBy::SessionEnded { .. })
    ));
}

#[test]
fn close_by_non_participant_session_is_refused() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    let conn = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();
    let err = svc
        .close(
            ConnectionCaller::Session(session_id(0x03)),
            conn,
            "t1",
            None,
        )
        .unwrap_err();
    assert!(err.to_string().contains("not a participant"));
}

#[test]
fn unregister_session_removes_from_peer_lookups() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    let before = svc.list_peers(session_id(0x01), PeerScope::Focus).unwrap();
    assert_eq!(before.len(), 1);

    svc.unregister_session(session_id(0x02));
    let after = svc.list_peers(session_id(0x01), PeerScope::Focus).unwrap();
    assert!(after.is_empty());
}

#[test]
fn deny_marks_pair_as_recently_denied() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    let RequestOutcome::Pending { request_id, .. } = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap()
    else {
        panic!("expected pending");
    };
    // Before denial, the pair is not "recently denied".
    assert!(!svc.pair_recently_denied(session_id(0x01), session_id(0x02)));
    svc.deny_request(request_id, DecisionBy::User, "t1", None)
        .unwrap();
    // After denial, it is.
    assert!(svc.pair_recently_denied(session_id(0x01), session_id(0x02)));
    // And the reverse direction is independent.
    assert!(!svc.pair_recently_denied(session_id(0x02), session_id(0x01)));
}

#[test]
fn focus_override_short_circuits_workspace_default_for_requests_in_that_focus() {
    let svc = service();
    // The test workspace requires approval.
    // But focus 0x10 has been overridden to AutoAllowFocus.
    let focus = focus_id(0x10);
    svc.set_focus_policy_override(focus, Some(ConnectionPolicy::AutoAllowFocus))
        .unwrap();

    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "A"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "B"),
    );

    // A request within the overridden focus auto-allows even though the
    // workspace default would have asked.
    let outcome = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap();
    assert!(matches!(outcome, RequestOutcome::Allowed { .. }));

    // Clearing the override restores the workspace default behaviour.
    svc.set_focus_policy_override(focus, None).unwrap();
    register(
        &svc,
        session_id(0x03),
        address(AgentKind::CodexCli, None, (focus, "F"), "C"),
    );
    let outcome = svc
        .request_connection(session_id(0x01), session_id(0x03), "r2", "t2", "t12")
        .unwrap();
    assert!(matches!(outcome, RequestOutcome::Pending { .. }));
}

#[test]
fn block_pair_short_circuits_request_connection() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );

    svc.block_pair_for(session_id(0x01), session_id(0x02), Duration::from_secs(600));

    let outcome = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t0", "t10")
        .unwrap();
    match outcome {
        RequestOutcome::BlockedByPair {
            blocked_until_secs,
            reason,
        } => {
            assert!(blocked_until_secs <= 600);
            assert!(reason.contains("blocked by user"));
        }
        other => panic!("expected BlockedByPair, got {other:?}"),
    }

    // Clearing the block restores normal behaviour.
    svc.clear_pair_block(session_id(0x01), session_id(0x02));
    let outcome = svc
        .request_connection(session_id(0x01), session_id(0x02), "r", "t2", "t12")
        .unwrap();
    assert!(matches!(outcome, RequestOutcome::Pending { .. }));
}

#[test]
fn user_open_refuses_duplicate_open_pair() {
    let svc = service();
    let focus = focus_id(0x10);
    register(
        &svc,
        session_id(0x01),
        address(AgentKind::ClaudeCode, None, (focus, "F"), "C"),
    );
    register(
        &svc,
        session_id(0x02),
        address(AgentKind::CortexCode, None, (focus, "F"), "X"),
    );
    svc.user_open(session_id(0x01), session_id(0x02), "r", "t0")
        .unwrap();
    let err = svc
        .user_open(session_id(0x01), session_id(0x02), "r", "t1")
        .unwrap_err();
    assert!(err.to_string().contains("already exists"));
}

#[test]
fn queued_mail_is_idempotent_and_only_recipient_can_acknowledge() {
    use serde_json::json;
    let svc = service();
    let (a, b, c) = (session_id(1), session_id(2), session_id(3));
    for id in [a, b, c] {
        register(
            &svc,
            id,
            address(AgentKind::ClaudeCode, None, (focus_id(1), "f"), "s"),
        );
    }
    let call = |who, op, args| svc.mail_call(who, op, args, &crate::SystemClock);
    let args = json!({"to":b,"text":"question","key":"q1"});
    let pending = call(a, "mail.send", args.clone()).unwrap();
    assert_eq!(pending["state"], "pending");
    assert_eq!(pending, call(a, "mail.send", args.clone()).unwrap());
    assert!(call(a, "mail.send", json!({"to":b,"text":"other","key":"q1"})).is_err());
    let request = svc
        .list_pending_requests()
        .unwrap()
        .pop()
        .unwrap()
        .pending_request
        .unwrap();
    svc.accept_request(request.request_id, DecisionBy::User, "now")
        .unwrap();
    let receipt = call(a, "mail.send", args).unwrap();
    assert_eq!(receipt["state"], "stored");
    assert_eq!(receipt["submissionId"], pending["submissionId"]);
    let inbox = || call(b, "mail.inbox", json!({})).unwrap()["messages"].clone();
    assert_eq!(inbox()[0]["id"], receipt["messageId"]);
    assert_eq!(inbox().as_array().unwrap().len(), 1);
    let ack = json!({"ack":[receipt["messageId"]]});
    assert!(call(c, "mail.inbox", ack.clone()).is_err());
    assert!(call(a, "mail.inbox", ack).is_err());
    assert!(call(c, "mail.status", json!({"id":receipt["messageId"]})).is_err());
    let reply = call(
        b,
        "mail.send",
        json!({"to":receipt["conversationId"],"replyTo":receipt["messageId"],"text":"answer"}),
    )
    .unwrap();
    assert_eq!(inbox(), json!([]));
    assert!(call(a, "mail.status", json!({"id":"q1"})).unwrap()["acknowledgedAt"].is_string());
    let msg = call(a, "mail.inbox", json!({})).unwrap()["messages"][0].clone();
    assert_eq!(msg["replyTo"], receipt["messageId"]);
    assert_eq!(msg["id"], reply["messageId"]);
}

#[test]
fn expired_request_cannot_release_queued_mail() {
    let svc = service();
    let (a, b) = (session_id(1), session_id(2));
    for id in [a, b] {
        register(
            &svc,
            id,
            address(AgentKind::CodexCli, None, (focus_id(1), "f"), "s"),
        );
    }
    let RequestOutcome::Pending { request_id, .. } = svc
        .request_connection(a, b, "test", "2026-01-01T00:00:00Z", "2026-01-01T00:00:10Z")
        .unwrap()
    else {
        panic!()
    };
    assert!(
        svc.accept_request(request_id, DecisionBy::User, "2026-01-01T00:00:10Z")
            .is_err()
    );
    assert_eq!(svc.poll_decision(request_id), Some(WaitOutcome::Denied));
}

#[test]
fn workspace_messaging_never_expands_older_permissions() {
    let repo: Arc<dyn ConnectionRepository> = Arc::new(InMemoryConnectionRepository::new());
    for policy in [
        None,
        Some(ConnectionPolicy::AlwaysAsk),
        Some(ConnectionPolicy::AutoAllowFocus),
        Some(ConnectionPolicy::AutoAllowProject),
        Some(ConnectionPolicy::Off),
    ] {
        repo.save_collaboration(&Collaboration {
            policy,
            ..Default::default()
        })
        .unwrap();
        let svc = ConnectionService::new(repo.clone());
        assert_eq!(svc.current_policy(), ConnectionPolicy::Off);
        assert_eq!(repo.collaboration().unwrap().policy, policy);
    }
    repo.save_collaboration(&Collaboration {
        policy: Some(ConnectionPolicy::AutoAllowWorkspace),
        topics: HashMap::from([(focus_id(1), ConnectionPolicy::Off)]),
    })
    .unwrap();
    let svc = ConnectionService::new(repo.clone());
    assert!(!svc.agent_messaging_enabled());
    svc.set_agent_messaging_enabled(true).unwrap();
    assert!(repo.collaboration().unwrap().topics.is_empty());
    assert!(ConnectionService::new(repo).agent_messaging_enabled());
}

#[test]
fn workspace_messaging_allows_cross_project_then_revokes_both_sessions() {
    let repo: Arc<dyn ConnectionRepository> = Arc::new(InMemoryConnectionRepository::new());
    let svc = ConnectionService::new(repo.clone());
    let launch = |n| {
        register(
            &svc,
            session_id(n),
            address(
                AgentKind::CodexCli,
                Some((project_id(n), "Project")),
                (focus_id(n), "Topic"),
                "Agent",
            ),
        )
    };
    launch(1);
    assert_eq!(svc.registered_session_count(), 0);
    svc.set_agent_messaging_enabled(true).unwrap();
    launch(1);
    launch(2);
    let RequestOutcome::Allowed { connection_id } = svc
        .request_connection(session_id(1), session_id(2), "Question", "t0", "t10")
        .unwrap()
    else {
        panic!("workspace messaging requires no local approval")
    };
    svc.set_agent_messaging_enabled(false).unwrap();
    assert_eq!(svc.registered_session_count(), 0);
    assert!(
        !svc.get_connection(connection_id)
            .unwrap()
            .unwrap()
            .is_open()
    );
    assert!(!ConnectionService::new(repo).agent_messaging_enabled());
    svc.set_agent_messaging_enabled(true).unwrap();
    assert_eq!(svc.registered_session_count(), 0);
}

#[test]
fn replying_to_the_sender_uses_only_the_original_open_conversation() {
    use serde_json::json;
    let svc = service();
    svc.set_agent_messaging_enabled(true).unwrap();
    let (a, b, c) = (session_id(1), session_id(2), session_id(3));
    for id in [a, b, c] {
        register(
            &svc,
            id,
            address(AgentKind::ClaudeCode, None, (focus_id(1), "f"), "s"),
        );
    }
    let send = |who, args| svc.mail_call(who, "mail.send", args, &crate::SystemClock);
    let first = send(a, json!({"to":b, "text":"question"})).unwrap();
    let reply = json!({"to":a, "replyTo":first["messageId"], "text":"answer"});
    assert!(send(c, reply.clone()).is_err());
    let mut wrong = reply.clone();
    wrong["to"] = json!(c);
    assert!(send(b, wrong).is_err());
    assert!(svc.list_connections_for(c).unwrap().is_empty());
    let result = send(b, reply.clone()).unwrap();
    assert_eq!(result["conversationId"], first["conversationId"]);
    assert_eq!(result["state"], "stored");
    assert!(svc.inbox_notice(b).unwrap().is_empty());
    let cid = serde_json::from_value(first["conversationId"].clone()).unwrap();
    svc.close(ConnectionCaller::User, cid, "now", None).unwrap();
    let newer = send(a, json!({"to":b, "text":"another question"})).unwrap();
    assert_ne!(newer["conversationId"], first["conversationId"]);
    assert!(send(b, reply).is_err());
}
