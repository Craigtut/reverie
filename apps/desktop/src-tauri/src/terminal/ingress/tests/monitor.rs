//! Installed CLI test. A synthetic sender reaches a blank Claude terminal via
//! the host proxy. Both the model and the agent homes are isolated fixtures.
//! The listener makes Claude report `busy` forever, so this also checks that a
//! finished turn settles and stays settled.
use super::*;
use anyhow::ensure;
use reverie_core::{
    ActivityState, ActivityStatus, TerminalSpawnSpec,
    agents::CommandSpec,
    claude_activity::ClaudeSessionStatus,
    connection_service::{RequestOutcome, WakeStatus},
    hook_config::{hook_url, write_claude_settings},
    hook_server::start_hook_server_with,
    pty::PtyProcess,
};
use serde_json::json;
use std::fs;
use std::time::Instant;

/// One finished assistant turn, streamed the way Claude Code expects it.
fn finished_turn() -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let body: String = [
        json!({"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant",
            "model":"test","content":[],"stop_reason":null,"stop_sequence":null,
            "usage":{"input_tokens":1,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"ok"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},
            "usage":{"output_tokens":1}}),
        json!({"type":"message_stop"}),
    ]
    .iter()
    .map(|event| {
        let name = event["type"].as_str().unwrap_or_default();
        format!("event: {name}\ndata: {event}\n\n")
    })
    .collect();
    let header = tiny_http::Header::from_bytes("Content-Type", "text/event-stream").unwrap();
    tiny_http::Response::from_string(body).with_header(header)
}

/// Wait for the turn to end, then ask Claude itself what the poll would see.
fn assert_settles(hooks: &HookServerHandle, home: &Path, cwd: &Path) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(10);
    let stopped = loop {
        let left = until.saturating_duration_since(Instant::now());
        if let ActivityUpdate::State { state, .. } = hooks.events.recv_timeout(left)?
            && state.status == ActivityStatus::AwaitingInput
        {
            break state;
        }
    };
    ensure!(
        !stopped.has_work_in_flight(),
        "The listener counted as work"
    );
    let output = std::process::Command::new("claude")
        .args(["agents", "--json"])
        .env("CLAUDE_CONFIG_DIR", home)
        .current_dir(cwd)
        .output()?;
    let sessions: Vec<ClaudeSessionStatus> = serde_json::from_slice(&output.stdout)?;
    let session = sessions
        .iter()
        .find(|s| s.session_id == stopped.session_id)
        .ok_or_else(|| anyhow::anyhow!("Claude did not list the session"))?;
    ensure!(session.reconcile(&stopped, "later").is_none(), "Reopened");
    // Claude does say `busy` here. The same answer resumes real background work.
    let waiting = ActivityState {
        work_in_flight: Some(true),
        ..stopped
    };
    ensure!(
        session
            .reconcile(&waiting, "later")
            .is_some_and(|s| s.status == ActivityStatus::Working),
        "Claude no longer reports busy for the listener"
    );
    Ok(())
}

#[test]
#[ignore = "requires installed Claude Code and the debug bridge"]
fn managed_terminal_accepts_monitor_mail() -> Result<()> {
    let tmp = tempfile::tempdir_in("/tmp")?;
    let dir = tmp.path().canonicalize()?;
    let home = dir.join(".claude");
    fs::create_dir(&home)?;
    fs::write(
        home.join(".claude.json"),
        json!({
            "hasCompletedOnboarding":true,"lastOnboardingVersion":"2.1.353","theme":"dark",
            "projects":{(dir.display().to_string()):{"hasTrustDialogAccepted":true}}
        })
        .to_string(),
    )?;
    let model = Server::http("127.0.0.1:0").map_err(anyhow::Error::from_boxed)?;
    let host = HostIngress::bind(&dir)?;
    let (svc, info) = crate::bridge::start_bridge(
        dir.join("runtime"),
        Arc::new(InMemoryConnectionRepository::new()),
        None,
    )?;
    svc.set_agent_messaging_enabled(true)?;
    let hooks = start_hook_server_with(Some(svc.clone()))?;
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let mut registration = Registration::default();
    let secret = Uuid::new_v4().to_string();
    for id in [a, b] {
        let peer = RegisteredSession {
            session_id: id,
            secret: if id == b {
                secret.clone()
            } else {
                Uuid::new_v4().to_string()
            },
            address: SessionAddress {
                agent_kind: if id == b {
                    AgentKind::ClaudeCode
                } else {
                    AgentKind::CodexCli
                },
                project_id: None,
                project_name: None,
                focus_id: a,
                focus_title: "Test".into(),
                session_title: "Test".into(),
            },
        };
        svc.register_session(peer.clone());
        if id == b {
            registration.bridge = Some(peer)
        }
    }
    registration.register_hook(
        &hooks.control,
        &Default::default(),
        b,
        HookSource::ClaudeCode,
        "test".into(),
    );
    let targets = Targets {
        hook_port: Some(hooks.port()),
        bridge_socket: Some(info.socket_path),
    };
    host.attach(registration.clone(), targets.clone());
    let RequestOutcome::Allowed { connection_id } =
        svc.request_connection(a, b, "test", "now", "later")?
    else {
        anyhow::bail!("route unavailable")
    };
    svc.send_message(a, connection_id, "fixture mail 123", "now")?;
    let settings = write_claude_settings(
        &dir.join("settings"),
        &hook_url(HookSource::ClaudeCode, host.endpoints().hook_port, "test"),
        None,
    )?;
    let helper = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/debug/reverie-bridge")
        .canonicalize()?;
    let mut cmd = CommandSpec::new("/usr/bin/env", &dir).with_args([
        "-i".to_owned(),
        format!("PATH={}", std::env::var("PATH")?),
        "TERM=xterm-256color".into(),
        "LANG=en_US.UTF-8".into(),
        format!("HOME={}", dir.display()),
        format!("CLAUDE_CONFIG_DIR={}", home.display()),
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1".into(),
        "ANTHROPIC_AUTH_TOKEN=dummy".into(),
        format!("ANTHROPIC_BASE_URL=http://{}", model.server_addr()),
        format!("REVERIE_SESSION_ID={b}"),
        format!("REVERIE_SESSION_SECRET={secret}"),
        format!(
            "REVERIE_BRIDGE_SOCK={}",
            host.endpoints().bridge_socket.display()
        ),
        "claude".into(),
        "--strict-mcp-config".into(),
        "--model".into(),
        "sonnet".into(),
        "--settings".into(),
        settings.config_file.display().to_string(),
    ]);
    crate::bridge_launch::configure(
        &mut cmd,
        AgentKind::ClaudeCode,
        &crate::bridge_installer::BridgeBinaries {
            reverie_bridge: helper.clone(),
            preturn_hook: PathBuf::new(),
        },
        &crate::bridge_installer::BridgeInstallationStatus {
            mcp_installed: false,
            hook_installed: false,
            mismatched_paths: false,
        },
    )?;
    crate::bridge_launch::attach_monitor(&mut cmd, &dir, &helper)?;
    let (mut reader, control) = PtyProcess::spawn(b, &TerminalSpawnSpec::new(cmd))?.split();
    let responder = control.clone();
    thread::spawn(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = reader.read_chunk(&mut buf) {
            if n == 0 {
                break;
            }
            if buf[..n].windows(4).any(|v| v == b"\x1b[6n") {
                let _ = responder.write_input(b"\x1b[1;1R");
            }
        }
    });
    let receive = |needle: &str| -> Result<()> {
        let until = Instant::now() + Duration::from_secs(20);
        while let Some(mut request) =
            model.recv_timeout(until.saturating_duration_since(Instant::now()))?
        {
            let mut body = String::new();
            request.as_reader().read_to_string(&mut body)?;
            let _ = request.respond(finished_turn());
            if body.contains(needle) {
                ensure!(body.contains("task-notification") && body.contains("reveriePeerMessages"));
                ensure!(!body.contains("Call the Reverie inbox tool"));
                return Ok(());
            }
        }
        anyhow::bail!("Monitor did not deliver {needle} to the model endpoint")
    };
    let result = (|| -> Result<()> {
        receive("fixture mail 123")?;
        let first = svc.list_messages(a, connection_id, 0)?;
        ensure!(matches!(
            svc.wake_status(&first[0])?,
            WakeStatus::HandedOff { .. }
        ));
        assert_settles(&hooks, &home, &dir)?;
        host.detach();
        svc.send_message(a, connection_id, "fixture mail 456", "later")?;
        // Stay offline through the cooldown so the monitor must reconnect.
        thread::sleep(Duration::from_secs(4));
        let messages = svc.list_messages(a, connection_id, 0)?;
        ensure!(matches!(svc.wake_status(&messages[1])?, WakeStatus::Queued));
        host.attach(registration, targets);
        receive("fixture mail 456")?;
        ensure!(matches!(
            svc.wake_status(&messages[1])?,
            WakeStatus::HandedOff { .. }
        ));
        Ok(())
    })();
    let _ = control.terminate();
    result
}
