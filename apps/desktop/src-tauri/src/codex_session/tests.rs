use super::*;
use reverie_core::{TerminalSpawnSpec, pty::PtyProcess};
use std::{fs, thread};

#[test]
fn only_durable_user_threads_can_receive_a_turn() {
    let mut row = json!({"threadSource":"user","ephemeral":false,"parentThreadId":null});
    assert!(user_thread(&row));
    row["parentThreadId"] = json!("parent");
    assert!(!user_thread(&row));
    row["parentThreadId"] = Value::Null;
    row["threadSource"] = json!("thread_title");
    assert!(!user_thread(&row));
    row["threadSource"] = json!("user");
    row["ephemeral"] = json!(true);
    assert!(!user_thread(&row));
}

/// Run explicitly with the supported CLI installed. The temporary CLI
/// home trusts only the fixture folder. All inference goes to loopback.
#[test]
#[ignore = "requires installed Codex 0.177.x"]
fn managed_terminal_accepts_an_idle_turn_and_preserves_the_draft() -> Result<()> {
    let tmp = tempfile::tempdir_in("/tmp")?;
    let cwd = tmp.path().canonicalize()?;
    let home = cwd.join(".codex");
    fs::create_dir(&home)?;
    fs::write(
        home.join("config.toml"),
        format!(
            "[projects.\"{}\"]\ntrust_level=\"trusted\"\n",
            cwd.display()
        ),
    )?;
    let http = tiny_http::Server::http("127.0.0.1:0").map_err(anyhow::Error::from_boxed)?;
    let port = http.server_addr().to_ip().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        while let Ok(Some(mut req)) = http.recv_timeout(Duration::from_secs(10)) {
            if !req.url().starts_with("/v1/responses") {
                let _ = req.respond(tiny_http::Response::empty(404));
                continue;
            }
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            let _ = tx.send(body);
            let events = concat!(
                "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_a\"}}\n\n",
                "event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"id\":\"msg_a\",\"content\":[{\"type\":\"output_text\",\"text\":\"ok\"}]}}\n\n",
                "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_a\",\"status\":\"completed\",\"output\":[]}}\n\n"
            );
            let _ = req.respond(
                tiny_http::Response::from_string(events).with_header(
                    "Content-Type: text/event-stream"
                        .parse::<tiny_http::Header>()
                        .unwrap(),
                ),
            );
        }
    });
    let mut cmd = CommandSpec::new("codex", &cwd);
    for (key, path) in [("HOME", &cwd), ("CODEX_HOME", &home)] {
        cmd.env.insert(key.into(), path.display().to_string());
    }
    cmd.args.extend([
        "--cd".into(),
        cwd.display().to_string(),
        "--ask-for-approval".into(),
        "on-request".into(),
    ]);
    for kv in [
        "model_provider=\"localtest\"".to_owned(),
        format!(
            r#"model_providers.localtest={{name="test",base_url="http://127.0.0.1:{port}/v1",wire_api="responses",request_max_retries=0,stream_max_retries=0}}"#
        ),
        "analytics.enabled=false".into(),
        "check_for_update_on_startup=false".into(),
    ] {
        cmd.args.extend(["-c".into(), kv]);
    }
    let helper = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/debug/reverie-bridge")
        .canonicalize()
        .context("Build the reverie-bridge binary first")?;
    let (service, info) = crate::bridge::start_bridge(
        cwd.join("bridge"),
        Arc::new(reverie_core::InMemoryConnectionRepository::new()),
        None,
    )?;
    let session_id = Uuid::new_v4();
    let secret = crate::bridge::mint_session_secret();
    service.register_session(reverie_core::RegisteredSession {
        session_id,
        secret: secret.clone(),
        address: reverie_core::SessionAddress {
            agent_kind: reverie_core::AgentKind::CodexCli,
            project_id: None,
            project_name: None,
            focus_id: Uuid::new_v4(),
            focus_title: "Test".into(),
            session_title: "Test".into(),
        },
    });
    cmd.env
        .insert("REVERIE_SESSION_ID".into(), session_id.to_string());
    cmd.env.insert("REVERIE_SESSION_SECRET".into(), secret);
    cmd.env.insert(
        "REVERIE_BRIDGE_SOCK".into(),
        info.socket_path.display().to_string(),
    );
    crate::bridge_launch::configure(
        &mut cmd,
        reverie_core::AgentKind::CodexCli,
        &crate::bridge_installer::BridgeBinaries {
            reverie_bridge: helper,
            preturn_hook: PathBuf::new(),
        },
        &crate::bridge_installer::BridgeInstallationStatus {
            mcp_installed: false,
            hook_installed: false,
            mismatched_paths: false,
        },
    )?;
    cmd.args.push("hello".into());
    let _server = Server::start(&mut cmd, &cwd)?;
    let (mut reader, control) =
        PtyProcess::spawn(Uuid::new_v4(), &TerminalSpawnSpec::new(cmd))?.split();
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
    let result = (|| -> Result<()> {
        let wait = |text: &str| -> Result<()> {
            let until = Instant::now() + Duration::from_secs(8);
            while Instant::now() < until {
                if rx
                    .recv_timeout(until.saturating_duration_since(Instant::now()))?
                    .contains(text)
                {
                    return Ok(());
                }
            }
            bail!("Expected model input missing")
        };
        wait("hello")?;
        let path = cwd.join(SOCKET);
        let mut client = Client::open(&path)?;
        let list = client.call("thread/loaded/list", json!({}))?;
        let mut id = None;
        for t in list["data"].as_array().unwrap() {
            if user_thread(&client.call("thread/read", json!({"threadId":t}))?["thread"]) {
                id = t.as_str();
            }
        }
        let id = id.context("Missing user thread")?;
        control.write_input(b"draft token 5280")?;
        thread::sleep(Duration::from_millis(400));
        assert!(try_turn(&path, id, &|| false).is_err());
        assert!(matches!(
            try_turn(&path, id, &|| true)?,
            WakeResult::Attempted
        ));
        wait(NOTICE)?;
        thread::sleep(Duration::from_millis(400));
        control.write_input(b"\r")?;
        wait("draft token 5280")?;
        Ok(())
    })();
    let _ = control.terminate();
    result
}
