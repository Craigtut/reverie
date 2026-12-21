use super::*;
use reverie_core::approval::ApprovalDecision;
use reverie_core::bridge_protocol::{BridgeRequest, BridgeResponse, HandshakeParams, methods};
use reverie_core::domain::AgentKind;
use reverie_core::{
    ActivityUpdate, ConnectionService, HookServerHandle, HookSource, InMemoryConnectionRepository,
    RegisteredSession, SessionAddress, SystemClock, serve_connection, start_hook_server,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(4);

fn post(port: u16, token: &str, event: &str) -> String {
    post_tool(port, token, event, "Bash")
}

fn post_tool(port: u16, token: &str, event: &str, tool: &str) -> String {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    let body = serde_json::json!({"hook_event_name":event,"session_id":"native","tool_name":tool})
        .to_string();
    write!(socket,"POST /hooks/claude/{token} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    let mut result = String::new();
    socket.read_to_string(&mut result).unwrap();
    result
}

fn attach_hooks(host: &HostIngress, id: Uuid) -> HookServerHandle {
    let runtime = start_hook_server().unwrap();
    let mut registration = Registration::default();
    registration.register_hook(
        &runtime.control,
        &Default::default(),
        id,
        HookSource::ClaudeCode,
        "test".into(),
    );
    host.attach(
        registration,
        Targets {
            hook_port: Some(runtime.port()),
            ..Default::default()
        },
    );
    runtime
}

#[test]
fn detached_hooks_keep_identity_and_reject_wrong_token() {
    let dir = tempfile::tempdir().unwrap();
    let host = HostIngress::bind(dir.path()).unwrap();
    let port = host.endpoints().hook_port;
    let id = Uuid::new_v4();
    let first = attach_hooks(&host, id);
    host.detach();
    drop(first);
    assert!(post(port, "wrong", "SessionStart").contains(" 401 "));
    assert!(post(port, "test", "SessionStart").contains(" 204 "));
    let second = attach_hooks(&host, id);
    let update = second.events.recv_timeout(WAIT).unwrap();
    assert!(
        matches!(update, ActivityUpdate::State {session_boundary:true,state,..} if state.session_id=="native")
    );
    // Complete a live POST so the prior replay has its HTTP acknowledgement
    // before another disconnect.
    assert!(post(port, "test", "UserPromptSubmit").contains(" 204 "));
    second.events.recv_timeout(WAIT).unwrap();
    host.detach();
    assert!(post_tool(port, "test", "PermissionRequest", "AskUserQuestion").contains(" 204 "));
    let second = attach_hooks(&host, id);
    assert!(matches!(
        second.events.recv_timeout(WAIT).unwrap(),
        ActivityUpdate::State {
            session_boundary: false,
            ..
        }
    ));
}

fn next_permission(runtime: &HookServerHandle) -> String {
    let ActivityUpdate::State { state, .. } = runtime.events.recv_timeout(WAIT).unwrap() else {
        panic!("expected a state")
    };
    state.awaiting_permission.unwrap().id
}

#[test]
fn permission_survives_runtime_change_and_ignores_the_old_card() {
    let dir = tempfile::tempdir().unwrap();
    let host = HostIngress::bind(dir.path()).unwrap();
    let port = host.endpoints().hook_port;
    let id = Uuid::new_v4();
    let first = attach_hooks(&host, id);
    let poster = thread::spawn(move || post(port, "test", "PermissionRequest"));
    let old_id = next_permission(&first);
    host.detach();
    assert!(post(port, "test", "UserPromptSubmit").contains(" 204 "));
    let second = attach_hooks(&host, id);
    let ActivityUpdate::State { state, .. } = second.events.recv_timeout(WAIT).unwrap() else {
        panic!("expected replay")
    };
    assert!(state.awaiting_permission.is_none());
    let new_id = next_permission(&second);
    assert!(
        !second
            .control
            .approvals
            .resolve(&(id, old_id.clone()), ApprovalDecision::Allow)
    );
    first
        .control
        .approvals
        .resolve(&(id, old_id), ApprovalDecision::Allow);
    assert!(
        second
            .control
            .approvals
            .resolve(&(id, new_id), ApprovalDecision::Deny)
    );
    let result = poster.join().unwrap();
    assert!(result.contains("\"behavior\":\"deny\""), "{result}");
}

fn call(helper: &mut BufReader<LocalStream>, request: &BridgeRequest) -> BridgeResponse {
    writeln!(
        helper.get_mut(),
        "{}",
        serde_json::to_string(request).unwrap()
    )
    .unwrap();
    let mut response = String::new();
    helper.read_line(&mut response).unwrap();
    serde_json::from_str(&response).unwrap()
}

fn attach_bridge(host: &HostIngress, path: PathBuf, session: &RegisteredSession) {
    let listener = LocalListener::bind(&path).unwrap();
    let service = Arc::new(ConnectionService::new(Arc::new(
        InMemoryConnectionRepository::new(),
    )));
    service.set_agent_messaging_enabled(true).unwrap();
    service.register_session(session.clone());
    thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        serve_connection(
            service,
            Arc::new(SystemClock),
            BufReader::new(socket.try_clone().unwrap()),
            socket,
        )
        .unwrap();
    });
    host.attach(
        Registration {
            bridge: Some(session.clone()),
            ..Default::default()
        },
        Targets {
            bridge_socket: Some(path),
            ..Default::default()
        },
    );
}

#[test]
fn one_helper_connection_survives_a_desktop_socket_change() {
    let dir = tempfile::tempdir().unwrap();
    let host = HostIngress::bind(dir.path()).unwrap();
    let session = RegisteredSession {
        session_id: Uuid::new_v4(),
        secret: "test".into(),
        address: SessionAddress {
            agent_kind: AgentKind::ClaudeCode,
            project_id: None,
            project_name: None,
            focus_id: Uuid::new_v4(),
            focus_title: "topic".into(),
            session_title: "session".into(),
        },
    };
    attach_bridge(&host, dir.path().join("first"), &session);
    let socket = LocalStream::connect(host.endpoints().bridge_socket).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    let mut helper = BufReader::new(socket);
    let handshake = BridgeRequest::new(
        1,
        methods::HANDSHAKE,
        &HandshakeParams {
            session_id: session.session_id,
            secret: session.secret.clone(),
            protocol_version: Some(1),
        },
    );
    assert!(call(&mut helper, &handshake).is_ok());
    let list = |id| BridgeRequest::new(id, methods::LIST_PEERS, &serde_json::json!({}));
    assert!(call(&mut helper, &list(2)).is_ok());
    host.detach();
    assert!(!call(&mut helper, &list(3)).is_ok());
    attach_bridge(&host, dir.path().join("second"), &session);
    assert!(call(&mut helper, &list(4)).is_ok());
}

#[test]
fn quiet_host_retries_a_rejected_lifecycle_event_without_a_new_request() {
    let dir = tempfile::tempdir().unwrap();
    let host = HostIngress::bind(dir.path()).unwrap();
    let id = Uuid::new_v4();
    let _runtime = attach_hooks(&host, id);
    host.detach();
    assert!(post(host.endpoints().hook_port, "test", "SessionStart").contains(" 204 "));
    let upstream = Server::http("127.0.0.1:0").unwrap();
    let registration = host.routes.lock().unwrap().registration.clone();
    host.attach(
        registration,
        Targets {
            hook_port: Some(upstream.server_addr().to_ip().unwrap().port()),
            ..Default::default()
        },
    );
    for status in [503, 204] {
        let mut request = upstream.recv_timeout(WAIT).unwrap().unwrap();
        let mut body = String::new();
        request.as_reader().read_to_string(&mut body).unwrap();
        assert!(body.contains("SessionStart"));
        request.respond(tiny_http::Response::empty(status)).unwrap();
    }
    assert!(
        upstream
            .recv_timeout(Duration::from_millis(1250))
            .unwrap()
            .is_none()
    );
}

#[cfg(target_os = "macos")]
mod monitor;
