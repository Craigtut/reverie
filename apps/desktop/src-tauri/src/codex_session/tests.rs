use super::*;
use reverie_core::{TerminalSpawnSpec, pty::PtyProcess};
use std::{fs, thread};

#[test]
fn only_resume_policy_moves_to_the_private_server() -> Result<()> {
    let mut command = Command::new("codex");
    let args = [
        "resume",
        "session",
        "--cd",
        "folder",
        "--sandbox",
        "workspace-write",
        "--ask-for-approval",
        "on-request",
        "-c",
        "approvals_reviewer=auto_review",
        "-c",
        "tui.fullscreen_transcript=true",
        "--",
        "--dangerously-bypass-approvals-and-sandbox",
    ]
    .map(str::to_owned);
    assert_eq!(resume_args(&args[2..], &mut command)?, args[2..]);
    assert_eq!(command.get_args().count(), 0);
    assert_eq!(
        resume_args(&args, &mut command)?,
        [
            "resume",
            "session",
            "--cd",
            "folder",
            "-c",
            "tui.fullscreen_transcript=true",
            "--",
            "--dangerously-bypass-approvals-and-sandbox",
        ]
    );
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            "-c",
            r#"sandbox_mode="workspace-write""#,
            "-c",
            r#"approval_policy="on-request""#,
            "-c",
            "approvals_reviewer=auto_review",
        ]
    );
    Ok(())
}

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
#[ignore = "requires installed Codex 0.177 or later"]
fn managed_terminal_accepts_idle_and_active_mail_and_preserves_the_draft() -> Result<()> {
    exercise_idle_turn(
        &[
            "--ask-for-approval",
            "on-request",
            "-c",
            "approvals_reviewer=user",
        ],
        ("on-request", "workspaceWrite"),
    )?;
    exercise_idle_turn(
        &["--dangerously-bypass-approvals-and-sandbox"],
        ("never", "dangerFullAccess"),
    )?;
    exercise_idle_turn(
        &[
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "never",
            "-c",
            "approvals_reviewer=user",
        ],
        ("never", "workspaceWrite"),
    )?;
    exercise_idle_turn(
        &[
            "--sandbox",
            "danger-full-access",
            "--ask-for-approval",
            "on-request",
            "-c",
            "approvals_reviewer=auto_review",
        ],
        ("on-request", "dangerFullAccess"),
    )
}

fn exercise_idle_turn(policy: &[&str], expected: (&str, &str)) -> Result<()> {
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
    let (started, sessions) = std::sync::mpsc::channel();
    thread::spawn(move || {
        while let Ok(Some(mut req)) = http.recv_timeout(Duration::from_secs(10)) {
            if req.url() == "/hooks/codex/test" {
                let event: Value = serde_json::from_reader(req.as_reader()).unwrap();
                if event["hook_event_name"] == "SessionStart" {
                    let _ = started.send(event["session_id"].as_str().unwrap().to_owned());
                }
                let _ = req.respond(tiny_http::Response::empty(204));
                continue;
            }
            if !req.url().starts_with("/v1/responses") {
                let _ = req.respond(tiny_http::Response::empty(404));
                continue;
            }
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            // Hold the model response until the test has inspected this request.
            let (release, held) = std::sync::mpsc::channel();
            let _ = tx.send((body, release));
            let _ = held.recv_timeout(Duration::from_secs(5));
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
    cmd.args.extend(["--cd".into(), cwd.display().to_string()]);
    cmd.args.extend(policy.iter().map(|flag| flag.to_string()));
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
    cmd.args
        .extend(reverie_core::codex_hooks::codex_hook_config_args(
            &helper.with_file_name("reverie-codex-hook"),
        ));
    cmd.env.insert("REVERIE_HOOK_PORT".into(), port.to_string());
    cmd.env.insert("REVERIE_HOOK_TOKEN".into(), "test".into());
    let (service, info) = crate::bridge::start_bridge(
        cwd.join("bridge"),
        Arc::new(reverie_core::InMemoryConnectionRepository::new()),
        None,
    )?;
    service.set_agent_messaging_enabled(true)?;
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
    let id = exercise_run(&cwd, &rx, &sessions, cmd.clone(), None, expected)?;
    exercise_run(&cwd, &rx, &sessions, cmd, Some(id), expected)?;
    Ok(())
}

fn exercise_run(
    cwd: &Path,
    rx: &std::sync::mpsc::Receiver<(String, std::sync::mpsc::Sender<()>)>,
    sessions: &std::sync::mpsc::Receiver<String>,
    mut cmd: CommandSpec,
    resume: Option<String>,
    expected: (&str, &str),
) -> Result<String> {
    if let Some(id) = &resume {
        cmd.args.splice(0..0, ["resume".to_owned(), id.clone()]);
    }
    let prompt = if resume.is_some() {
        "resumed test"
    } else {
        "hello"
    };
    cmd.args.push(prompt.into());
    let _server = Server::start(&mut cmd, cwd)?;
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
    let result = (|| -> Result<String> {
        let wait = |text: &str| -> Result<std::sync::mpsc::Sender<()>> {
            let until = Instant::now() + Duration::from_secs(8);
            while Instant::now() < until {
                let (body, release) = rx
                    .recv_timeout(until.saturating_duration_since(Instant::now()))
                    .with_context(|| format!("waiting for {text}"))?;
                if body.contains(text) {
                    return Ok(release);
                }
            }
            bail!("Expected model input missing")
        };
        wait(prompt)?;
        let path = cwd.join(SOCKET);
        let mut client = Client::open(&path)?;
        let native = sessions
            .recv_timeout(Duration::from_secs(2))
            .context("Missing SessionStart")?;
        let id = native.as_str();
        if let Some(expected) = &resume {
            assert_eq!(id, expected);
        }
        let draft = if resume.is_some() {
            "second draft 9324"
        } else {
            "draft token 5280"
        };
        let info = client.call("thread/resume", json!({"threadId":id}))?;
        assert_eq!(info["approvalPolicy"], expected.0);
        assert_eq!(info["sandbox"]["type"], expected.1);
        control.write_input(draft.as_bytes())?;
        thread::sleep(Duration::from_millis(400));
        assert!(try_turn(&path, id, "synthetic peer delivery", &|| false).is_err());
        assert!(matches!(
            try_turn(&path, id, "synthetic peer delivery", &|| true)?,
            WakeResult::HandedOff
        ));
        let held = wait("synthetic peer delivery")?;
        assert!(matches!(
            try_turn(&path, id, "mail during active turn", &|| true)?,
            WakeResult::HandedOff
        ));
        drop(held);
        wait("mail during active turn")?;
        let history = client.call("thread/read", json!({"threadId":id,"includeTurns":true}))?;
        let last = history["thread"]["turns"]
            .as_array()
            .unwrap()
            .last()
            .unwrap();
        assert!(
            last["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["type"] == "functionCallOutput"
                    && v.to_string().contains("synthetic peer delivery"))
        );
        assert!(
            !last["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["type"] == "userMessage")
        );
        thread::sleep(Duration::from_millis(400));
        control.write_input(b"\r")?;
        wait(draft)?;
        thread::sleep(Duration::from_millis(300));
        Ok(id.to_owned())
    })();
    let _ = control.terminate();
    result
}
