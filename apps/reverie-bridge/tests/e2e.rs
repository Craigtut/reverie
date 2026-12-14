//! Exercise both MCP lifecycles over real subprocess pipes.
use reverie_core::local_ipc::LocalListener;
use std::io::{BufRead, BufReader, Write};

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

use reverie_core::bridge_protocol::ListPeersResult;
use reverie_core::connection_repository::InMemoryConnectionRepository;
use reverie_core::connection_service::{ConnectionService, RegisteredSession, SessionAddress};
use reverie_core::domain::{AgentKind, SessionId};
use reverie_core::{FixedClock, serve_connection};
use serde_json::Value;
use tempfile::TempDir;
use uuid::Uuid;

const HELPER_BIN: &str = env!("CARGO_BIN_EXE_reverie-bridge");

#[test]
fn initialize_then_list_peers_through_stdio_mcp() {
    exercise(false);
}
#[test]
fn discover_then_list_peers_through_stdio_mcp() {
    exercise(true);
}

fn exercise(modern: bool) {
    let tmp = TempDir::new().expect("temp dir");
    let socket_path = tmp.path().join("reverie-bridge.sock");

    let service = Arc::new(ConnectionService::new(Arc::new(
        InMemoryConnectionRepository::new(),
    )));

    let caller_session_id: SessionId = Uuid::from_bytes([0xA1; 16]);
    let caller_secret = "caller-secret".to_owned();
    let peer_session_id: SessionId = Uuid::from_bytes([0xB2; 16]);

    let focus_id = Uuid::from_bytes([0x10; 16]);
    let caller_address = SessionAddress {
        agent_kind: AgentKind::ClaudeCode,
        project_id: None,
        project_name: None,
        focus_id,
        focus_title: "Inter-agent handoff design".to_owned(),
        session_title: "Claude orchestrator".to_owned(),
    };
    let peer_address = SessionAddress {
        agent_kind: AgentKind::CortexCode,
        project_id: None,
        project_name: None,
        focus_id,
        focus_title: "Inter-agent handoff design".to_owned(),
        session_title: "Cortex diagram".to_owned(),
    };

    service.register_session(RegisteredSession {
        session_id: caller_session_id,
        secret: caller_secret.clone(),
        address: caller_address.clone(),
    });
    service.register_session(RegisteredSession {
        session_id: peer_session_id,
        secret: "peer-secret".to_owned(),
        address: peer_address.clone(),
    });

    // Spin up the local bridge server in a background thread. It only
    // accepts one connection (from the helper) and runs serve_connection for
    // it before exiting; the test thread joins it at the end.
    let listener = LocalListener::bind(&socket_path).expect("bind local listener");
    let server_service = Arc::clone(&service);
    let server_thread = thread::Builder::new()
        .name("bridge-server-test".into())
        .spawn(move || {
            let (stream, _addr) = listener.accept().expect("accept helper connection");
            let reader = BufReader::new(stream.try_clone().expect("clone stream"));
            let writer = stream;
            serve_connection(
                server_service,
                Arc::new(FixedClock::new("2026-05-28T00:00:00Z")),
                reader,
                writer,
            )
            .expect("serves until eof");
        })
        .expect("spawn server thread");

    // Spawn the helper binary with our env.
    let mut helper = Command::new(HELPER_BIN)
        .env("REVERIE_SESSION_ID", caller_session_id.to_string())
        .env("REVERIE_SESSION_SECRET", &caller_secret)
        .env("REVERIE_BRIDGE_SOCK", &socket_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn helper");

    let mut helper_stdin = helper.stdin.take().expect("helper stdin");
    let helper_stdout = helper.stdout.take().expect("helper stdout");

    // Send: initialize -> notifications/initialized -> tools/list -> tools/call list_peers.
    let frames = [
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "e2e-test", "version": "0"}
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
            "params": {}
        }),
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }),
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "reverie.list_peers",
                "arguments": {"scope": "focus"}
            }
        }),
    ];

    let mut reader = BufReader::new(helper_stdout);
    let mut responses = Vec::new();
    for mut frame in frames {
        if modern {
            if frame["id"].is_null() {
                continue;
            }
            if frame["id"] == 1 {
                frame["method"] = "server/discover".into();
                frame["params"] = serde_json::json!({});
            }
            frame["params"]["_meta"] = serde_json::json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}});
        }
        writeln!(helper_stdin, "{frame}").unwrap();
        if frame["id"].is_null() {
            continue;
        }
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let value: Value = serde_json::from_str(&line).unwrap();
        assert!(value["error"].is_null(), "{value}");
        responses.push(value);
    }
    if modern {
        use serde_json::json;
        service
            .set_policy(reverie_core::ConnectionPolicy::AutoAllowFocus)
            .unwrap();
        let mut call = |id: u64, name: &str, args: Value| {
            let frame = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args,"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}});
            writeln!(helper_stdin, "{frame}").unwrap();
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            reply["result"]["structuredContent"].clone()
        };
        let peer =
            call(4, "peers", json!({"scope":"topic","query":"diagram"}))["peers"][0]["id"].clone();
        assert_eq!(peer, json!(peer_session_id));
        let send = json!({"to":peer,"text":"Question","key":"first"});
        let receipt = call(5, "send", send.clone());
        assert_eq!(receipt["state"], "stored");
        assert_eq!(receipt, call(6, "send", send));
        let cid = serde_json::from_value(receipt["conversationId"].clone()).unwrap();
        service
            .send_message(peer_session_id, cid, "Answer", "now")
            .unwrap();
        let inbox = call(7, "inbox", json!({}));
        assert_eq!(inbox["messages"][0]["text"], "Answer");
        assert_eq!(inbox, call(8, "inbox", json!({})));
        assert_eq!(
            call(9, "inbox", json!({"ack":[inbox["messages"][0]["id"]]}))["messages"],
            json!([])
        );
        assert_eq!(
            call(10, "status", json!({"id":cid}))["messages"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    drop(helper_stdin);
    // Allow the helper to clean up.
    let status = helper.wait().expect("helper exits");
    assert!(status.success(), "helper must exit with code 0");

    // Make sure the server side also returned cleanly.
    server_thread.join().expect("server thread joins");

    // ----- assertions -----

    // Response 1: initialize result advertises tools capability and serverInfo.
    let initialize = &responses[0];
    assert_eq!(initialize["id"], 1);
    if !modern {
        assert_eq!(initialize["result"]["protocolVersion"], "2024-11-05");
    }
    assert!(initialize["result"]["capabilities"]["tools"].is_object());
    let info = if modern {
        &initialize["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]
    } else {
        &initialize["result"]["serverInfo"]
    };
    assert_eq!(info["name"], "reverie-bridge");

    let tools_list = &responses[1];
    assert_eq!(tools_list["id"], 2);
    let tools = tools_list["result"]["tools"]
        .as_array()
        .expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(names, ["peers", "send", "inbox", "attention", "status"]);
    // Response 3: tools/call returns a CallToolResult whose text body
    // contains the ListPeersResult JSON; the inner peers array MUST contain
    // exactly the one peer registered in the same focus.
    let tools_call = &responses[2];
    assert_eq!(tools_call["id"], 3);
    let call_result = &tools_call["result"];
    assert_eq!(
        call_result["isError"].as_bool().unwrap_or(true),
        false,
        "tools/call result should not be an error: {call_result}"
    );
    let content = call_result["content"]
        .as_array()
        .expect("content array")
        .first()
        .expect("at least one content block");
    assert_eq!(content["type"], "text");
    let text = content["text"].as_str().expect("text body");
    assert_eq!(
        call_result["structuredContent"],
        serde_json::from_str::<Value>(text).unwrap()
    );
    let inner: ListPeersResult =
        serde_json::from_str(text).expect("text body parses as ListPeersResult");
    assert_eq!(
        inner.peers.len(),
        1,
        "expected exactly one peer in same focus, got {:?}",
        inner.peers,
    );
    assert_eq!(inner.peers[0].session_id, peer_session_id);
    assert_eq!(inner.peers[0].address.session_title, "Cortex diagram");
}

#[test]
fn helper_runs_degraded_mode_when_session_env_missing() {
    // Without `REVERIE_*` the helper does NOT crash. It runs the MCP loop
    // in unavailable mode so a non-Reverie CLI session does not surface a
    // "MCP startup failed" error to the user. Exit code is 0 and tools/list
    // returns an empty catalog.
    let helper = Command::new(HELPER_BIN)
        .env_remove("REVERIE_SESSION_ID")
        .env_remove("REVERIE_SESSION_SECRET")
        .env_remove("REVERIE_BRIDGE_SOCK")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn helper");
    degraded(helper);
}

#[test]
fn helper_runs_degraded_mode_when_bridge_socket_unreachable() {
    let tmp = TempDir::new().expect("temp dir");
    let socket_path = tmp.path().join("missing.sock");
    let helper = Command::new(HELPER_BIN)
        .env("REVERIE_SESSION_ID", Uuid::new_v4().to_string())
        .env("REVERIE_SESSION_SECRET", "s")
        .env("REVERIE_BRIDGE_SOCK", &socket_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn helper");
    degraded(helper);
}
fn degraded(mut helper: std::process::Child) {
    let mut stdin = helper.stdin.take().unwrap();
    let mut reader = BufReader::new(helper.stdout.take().unwrap());
    let mut line = String::new();
    writeln!(stdin,"{}",serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"protocolVersion":"2025-11-25","clientInfo":{"name":"test","version":"1"}}})).unwrap();
    reader.read_line(&mut line).unwrap();
    line.clear();
    writeln!(
        stdin,
        "{}",
        serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    writeln!(
        stdin,
        "{}",
        serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})
    )
    .unwrap();
    reader.read_line(&mut line).unwrap();
    drop(stdin);
    assert!(helper.wait().unwrap().success());
    let parsed: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(parsed["result"]["tools"], serde_json::json!([]));
}

#[test]
fn codex_prompt_binary_relays_the_notice_and_never_treats_prompt_text_as_approval() {
    use std::{io::Read, net::TcpListener};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let notice = r#"{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"Call inbox"}}"#;
    let server = thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(sock.try_clone().unwrap());
        let mut len = 0;
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some(size) = line.strip_prefix("Content-Length: ") {
                len = size.trim().parse().unwrap();
            }
        }
        reader.read_exact(&mut vec![0; len]).unwrap();
        write!(
            sock,
            "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{notice}",
            notice.len()
        )
        .unwrap();
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_reverie-codex-hook"))
        .env("REVERIE_HOOK_TOKEN", "test")
        .env("REVERIE_HOOK_PORT", port.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            br#"{"hook_event_name":"UserPromptSubmit","prompt":"Explain PermissionRequest"}"#,
        )
        .unwrap();
    let result = child.wait_with_output().unwrap();
    server.join().unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, notice.as_bytes());
}
