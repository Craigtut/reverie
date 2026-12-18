//! Exercise Tauri commands through mock windows with the session fixture.
//! Each node has its own temporary workspace and uses loopback.
mod terminal;
use super::Desktop as Fixture;
use super::*;
use crate::peers::Peers;
use serde_json::{Value, json};
use tauri::{
    App, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody},
    test::{self, MockRuntime},
    webview::InvokeRequest,
};
use tokio::runtime::Runtime;

type Window = WebviewWindow<MockRuntime>;

fn invoke(window: &Window, request: Value) -> Result<Value, Value> {
    command(window, "device_link_action", json!({"request":request}))
}

fn command(window: &Window, name: &str, args: Value) -> Result<Value, Value> {
    call(window, name, args).map(|body| body.deserialize().unwrap())
}

fn call(window: &Window, name: &str, args: Value) -> Result<InvokeResponseBody, Value> {
    let (reply, done) = std::sync::mpsc::sync_channel(1);
    window.as_ref().clone().on_message(
        InvokeRequest {
            cmd: name.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: if cfg!(windows) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: test::INVOKE_KEY.into(),
        },
        Box::new(move |_, _, response, _, _| {
            let _ = reply.send(response);
        }),
    );
    match done
        .recv_timeout(Duration::from_secs(10))
        .expect("desktop command timeout")
    {
        InvokeResponse::Ok(value) => Ok(value),
        InvokeResponse::Err(error) => Err(error.0),
    }
}

struct Desktop {
    app: App<MockRuntime>,
    main: Window,
    task: JoinHandle<()>,
    delivery: Arc<Delivery>,
    frames: std::sync::mpsc::Receiver<(u32, usize, Vec<u8>)>,
    _root: tempfile::TempDir,
}

impl Desktop {
    fn new(runtime: &Runtime, name: &'static str) -> Self {
        let Fixture {
            links,
            task,
            delivery,
            _root,
            ..
        } = runtime.block_on(Fixture::open(name));
        let (push, frames) = std::sync::mpsc::sync_channel(4);
        let app = test::mock_builder()
            .channel_interceptor(move |webview, callback, index, body| {
                assert_eq!(webview.label(), "main");
                let InvokeResponseBody::Raw(bytes) = body else {
                    panic!("expected binary terminal channel")
                };
                push.try_send((callback.0, index, bytes.clone())).unwrap();
                true
            })
            .invoke_handler(tauri::generate_handler![
                crate::peers::links::device_link_action,
                crate::peers::peer_state,
                crate::peers::peer_command,
                crate::peers::links::terminal::device_link_terminal_open,
                crate::peers::links::terminal::device_link_terminal_action,
                crate::peers::links::terminal::device_link_terminal_history
            ])
            .build(test::mock_context(test::noop_assets()))
            .unwrap();
        let main = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        assert!(app.manage(Peers::default()));
        crate::peers::links::shutdown(app.handle()).unwrap();
        assert!(command(&main, "peer_state", json!({})).is_err());
        assert!(invoke(&main, json!({"action":"status"})).is_err());
        assert!(app.manage(links));
        let secondary = WebviewWindowBuilder::new(&app, "secondary", Default::default())
            .build()
            .unwrap();
        assert!(invoke(&secondary, json!({"action":"host"})).is_err());
        let desktop = Self {
            app,
            main,
            task,
            delivery,
            frames,
            _root,
        };
        assert_eq!(desktop.phase("idle")["revision"], "0");
        desktop
    }

    fn send(&self, request: Value) -> Value {
        invoke(&self.main, request).unwrap_or_else(|_| panic!("desktop command failed"))
    }

    fn phase(&self, phase: &str) -> Value {
        let started = std::time::Instant::now();
        loop {
            let status = self.send(json!({"action":"status"}));
            assert_eq!(status["result"], "status");
            for property in ["text", "qr", "decision", "number", "invitation", "secret"] {
                assert!(status.get(property).is_none());
            }
            if status["attempt"]["phase"] == phase {
                return status;
            }
            assert!(
                started.elapsed() < Duration::from_secs(12),
                "expected phase {phase}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn snapshot(&self) -> Value {
        let state = command(&self.main, "peer_state", json!({})).unwrap();
        assert_eq!(state["loadFailed"], false);
        state
    }

    fn observe(&self, ready: impl Fn(&Value) -> bool) -> Value {
        let started = std::time::Instant::now();
        loop {
            let state = self.snapshot();
            if ready(&state["devices"][0]) {
                return state;
            }
            assert!(
                started.elapsed() < Duration::from_secs(12),
                "workspace did not converge"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn close(self, runtime: &Runtime) {
        let links = self.app.state::<DesktopLinks>();
        let status = links.node().status();
        crate::peers::links::shutdown(self.app.handle()).unwrap();
        runtime.block_on(self.task).unwrap();
        let last = status.snapshot();
        assert!(!last.listening && !last.discovering && last.connected == 0);
        assert!(last.last_error.is_none());
    }
}

fn pair(a: &Desktop, b: &Desktop) -> Value {
    let abandoned = a.send(json!({"action":"host"}));
    a.send(json!({"action":"cancel","operation":abandoned["operation"]}));
    a.phase("cancelled");
    let offer = a.send(json!({"action":"host"}));
    assert_eq!(offer["result"], "invitation");
    assert!(offer["qr"].as_array().is_some_and(|rows| !rows.is_empty()));
    let join = b.send(json!({"action":"join","invitation":offer["text"]}));
    assert_eq!(join["result"], "started");
    let left = a.phase("reviewing");
    let right = b.phase("reviewing");
    assert_eq!(left["operation"], offer["operation"]);
    assert_eq!(right["operation"], join["operation"]);
    let one = a.send(json!({"action":"review","operation":left["operation"]}));
    let two = b.send(json!({"action":"review","operation":right["operation"]}));
    assert_eq!(one["name"], "Laptop");
    assert_eq!(two["name"], "Studio");
    assert!(one["number"].as_str().is_some_and(|s| s.len() == 6) && one["number"] == two["number"]);
    a.send(json!({"action":"approve","decision":one["decision"]}));
    b.send(json!({"action":"approve","decision":two["decision"]}));
    let left = a.phase("done");
    let right = b.phase("done");
    let id = &left["grants"][0]["pairing"];
    assert!(id.is_string() && id == &right["grants"][0]["pairing"]);
    assert_eq!(right["grants"][0]["peerConfirmed"], true);
    id.clone()
}

#[test]
fn i14_exit_requires_session_completion() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    let desktop = Desktop::new(&runtime, "Studio");
    desktop.task.abort();
    assert!(runtime.block_on(desktop.task).unwrap_err().is_cancelled());
    assert_eq!(
        crate::peers::links::shutdown(desktop.app.handle()),
        Err(Error::Cleanup)
    );
}

#[test]
fn i14_exit_with_a_live_workspace_drains_the_session() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    let a = Desktop::new(&runtime, "Studio");
    let b = Desktop::new(&runtime, "Laptop");
    pair(&a, &b);
    b.observe(|peer| peer["workspace"]["control"].is_object());
    a.close(&runtime);
    b.observe(|peer| peer["phase"] == "offline" && peer["workspace"].is_null());
    b.close(&runtime);
}

#[test]
fn i3_i4_i6_i7_i14_desktop_commands_pair_cancel_and_remove() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    let a = Desktop::new(&runtime, "Studio");
    let b = Desktop::new(&runtime, "Laptop");
    let id = pair(&a, &b);
    let state = a.observe(|peer| peer["workspace"]["control"].is_object());
    let reverse = b.observe(|peer| peer["workspace"]["control"].is_object());
    assert_eq!(state["devices"][0]["id"], id);
    let workspace = &state["devices"][0]["workspace"];
    assert_eq!(workspace["projects"][0]["name"], "Laptop");
    assert_eq!(
        reverse["devices"][0]["workspace"]["projects"][0]["name"],
        "Studio"
    );
    let operation = Uuid::new_v4();
    let create = json!({
        "viewerEpoch":state["viewerEpoch"],
        "request":{
            "owner":workspace["machineId"],
            "connection":workspace["control"]["connection"],
            "operationId":operation,
            "action":{"kind":"createTopic","projectId":workspace["projects"][0]["id"],"title":"Shared topic"}
        }
    });
    command(&a.main, "peer_command", create.clone()).unwrap();
    let result = a.observe(|peer| {
        let receipt = &peer["operation"];
        receipt["operationId"] == json!(operation)
            && receipt["status"] == "topicCreated"
            && peer["workspace"]["topics"]
                .as_array()
                .is_some_and(|topics| {
                    topics
                        .iter()
                        .any(|t| t["title"] == "Shared topic" && t["id"] == receipt["topicId"])
                })
    });
    assert_eq!(result["devices"][0]["phase"], "online");
    // Exercise the desktop command with a real outage. The local roster
    // survives, but only a saved list may be visible after the peer exits.
    assert_eq!(result["previews"], json!({}));
    b.close(&runtime);
    let offline = a.observe(|peer| peer["workspace"].is_null());
    let saved = &offline["previews"][id.as_str().unwrap()];
    assert_eq!(saved["projects"][0]["name"], "Laptop");
    assert!(
        saved["topics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "Shared topic")
    );
    assert!(saved.get("control").is_none());
    assert!(command(&a.main, "peer_command", create.clone()).is_err());
    let files = || {
        std::fs::read_dir(a._root.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|f| {
                f.file_name()
                    .to_string_lossy()
                    .starts_with("viewer-preview-")
            })
            .count()
    };
    assert_eq!(files(), 1);
    let removed = a.send(json!({"action":"remove","pairing":id}));
    assert_eq!(removed["durable"], "committed");
    assert_eq!(removed["cleanupComplete"], true);
    assert_eq!(files(), 0);
    assert!(a.snapshot()["devices"].as_array().unwrap().is_empty());
    let mut next = create;
    next["request"]["operationId"] = json!(Uuid::new_v4());
    assert!(command(&a.main, "peer_command", next).is_err());
    assert!(a.phase("done")["grants"].as_array().unwrap().is_empty());
    a.close(&runtime);
}

#[test]
fn i6_i14_installed_recovery_commands_require_the_current_confirmation() {
    use crate::peers::links::{
        installation::{Installation, Opened},
        startup,
        tests::installation::Item,
    };
    let dir = tempdir().unwrap();
    let root = dir.path().to_owned();
    let app = test::mock_builder()
        .invoke_handler(tauri::generate_handler![
            crate::peers::links::device_link_action,
            crate::peers::peer_state,
            crate::peers::peer_reload,
            crate::peers::peer_reset_pairings
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    assert!(app.manage(Peers::default()));
    assert!(app.manage(crate::state::ShutdownState::default()));
    let main = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let other = WebviewWindowBuilder::new(&app, "other", Default::default())
        .build()
        .unwrap();
    crate::peers::links::installation::machine_id(&root, true).unwrap();
    let staged = root.join("link-staged.v1");
    std::fs::write(&staged, b"interrupted").unwrap();
    startup::test_recovery(app.handle(), move |reset| {
        if let Some((recovery, token)) = reset {
            recovery.reset(&root, token, Item::default())?;
        }
        match Installation::open(
            &root,
            false,
            ReleaseChannel::Development,
            "Fixture".into(),
            Item::default(),
            Item::default(),
        )? {
            Opened::Idle => Ok(None),
            Opened::Missing(recovery) => Ok(Some(recovery)),
            Opened::Ready(_) => panic!("unexpected provisioning"),
        }
    });
    let snapshot = || command(&main, "peer_state", json!({})).unwrap();
    let start = std::time::Instant::now();
    while snapshot()["loadFailed"] != true {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let failed = snapshot();
    assert!(invoke(&main, json!({"action":"host"})).is_err());
    assert!(command(&other, "peer_reload", json!({})).is_err());
    assert!(command(&main, "peer_reload", json!({})).is_err());
    let current = snapshot();
    assert_ne!(current["resetToken"], failed["resetToken"]);
    let reset = |window, token| command(window, "peer_reset_pairings", json!({"token":token}));
    assert!(reset(&main, &failed["resetToken"]).is_err());
    assert!(reset(&other, &current["resetToken"]).is_err());
    assert!(staged.is_file());
    reset(&main, &current["resetToken"]).unwrap();
    assert!(!staged.exists());
    assert_eq!(snapshot()["loadFailed"], false);
    assert_eq!(
        invoke(&main, json!({"action":"status"})).unwrap()["revision"],
        "idle"
    );
    assert!(reset(&main, &current["resetToken"]).is_err());
    crate::peers::links::shutdown(app.handle()).unwrap();
}
