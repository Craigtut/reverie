//! Exercise the shipped process boundary with an isolated terminal and no WebView.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

use anyhow::{Result, ensure};
use reverie_core::{CommandSpec, TerminalSpawnSpec, local_ipc::LocalStream};
use serde_json::{Value, json};
use uuid::Uuid;

#[cfg(all(target_os = "macos", feature = "update-rehearsal"))]
#[path = "session_host/macos.rs"]
mod macos;

#[path = "session_host/bridge.rs"]
mod bridge;

#[cfg(windows)]
#[path = "../src/terminal/host/windows_image.rs"]
#[allow(dead_code)]
mod windows_image;

const TIMEOUT: Duration = Duration::from_secs(8);

#[test]
#[ignore = "run as a child of the session host"]
fn terminal_fixture() {
    assert_eq!(std::env::var("REVERIE_TEST_CHILD").as_deref(), Ok("1"));
    fs::write("ready", "ready for reconnect").unwrap();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    if let Some(helper) = std::env::var_os("REVERIE_TEST_HOOK") {
        let status = Command::new(helper)
            .env_remove("REVERIE_CODEX_NOTIFY_CHAIN")
            .arg(json!({"pid": std::process::id(), "input": line.trim_end()}).to_string())
            .status()
            .unwrap();
        assert!(status.success());
    }
    fs::write("received", line.trim_end()).unwrap();
    // A title event must travel through the PTY and terminal parser.
    print!("\x1b]0;reply-{}\x07", std::process::id());
    std::io::stdout().flush().unwrap();
    thread::sleep(Duration::from_secs(30));
}

struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn send(mut stream: impl Write, message: Value) -> Result<()> {
    let data = serde_json::to_vec(&message)?;
    stream.write_all(&[0])?;
    stream.write_all(&(data.len() as u32).to_le_bytes())?;
    stream.write_all(&data)?;
    Ok(stream.flush()?)
}

fn receive(stream: &mut LocalStream) -> Result<Value> {
    loop {
        let mut header = [0; 5];
        stream.read_exact(&mut header)?;
        let size = u32::from_le_bytes(header[1..].try_into()?) as usize;
        ensure!(size < 32 * 1024 * 1024);
        let mut data = vec![0; size];
        stream.read_exact(&mut data)?;
        if header[0] == 0 {
            let event: Value = serde_json::from_slice(&data)?;
            ensure!(
                event["Failed"].is_null(),
                "host failed: {}",
                event["Failed"]
            );
            return Ok(event);
        }
    }
}

// Observe the child directly. Echoed input or stale screen contents do
// not prove that the original process received a command after reattach.
fn await_marker(dir: &std::path::Path, name: &str, expected: &str) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while fs::read_to_string(dir.join(name)).ok().as_deref() != Some(expected) {
        ensure!(Instant::now() < deadline, "child did not publish {name}");
        thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

#[test]
fn same_process_after_disconnect_accepts_input_and_stops() -> Result<()> {
    exercise_session(
        Path::new(env!("CARGO_BIN_EXE_reverie-desktop")),
        None,
        || Ok(()),
    )
}

#[cfg(windows)]
#[test]
#[ignore = "driven by scripts/windows-installer.ps1"]
fn installed_session_survives_upgrade() -> Result<()> {
    let trial = std::env::current_dir()?;
    let installed = PathBuf::from(fs::read_to_string(trial.join("install.txt"))?);
    ensure!(installed.join("reverie-hosts.lock").is_file());
    exercise_session(
        &installed.join("reverie-desktop.exe"),
        Some(&installed.join("reverie-codex-hook.exe")),
        || {
            fs::write(trial.join("disconnected"), [])?;
            let timeout = Instant::now() + Duration::from_secs(180);
            while !trial.join("updated").exists() {
                ensure!(!trial.join("abort").exists(), "installer failed");
                ensure!(Instant::now() < timeout, "installer timed out");
                thread::sleep(Duration::from_millis(100));
            }
            Ok(())
        },
    )
}

fn exercise_session(
    executable: &Path,
    helper: Option<&Path>,
    disconnected: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("session-hosts");
    let id = Uuid::new_v4();
    let socket = Uuid::new_v4();
    let secret = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let ticket = json!({
        "run":{"terminal_id":id, "session_id":session_id, "cols":80, "rows":24, "started_ms":1},
        "host_pid":0, "gated":true, "secret":secret, "socket_id":socket
    });
    let arg = "--reverie-session-host";
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new(executable);
        command.arg(arg);
        command
    };
    // The trial working directory outlives the process-wide image cache.
    #[cfg(windows)]
    let (mut command, guard) = windows_image::command(&std::env::current_dir()?, executable, arg)?;
    command
        .env("REVERIE_TEST_CHILD", "1")
        .current_dir(temp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    let mut host = Host(command.spawn()?);
    send(host.0.stdin.take().unwrap(), json!([root, ticket]))?;
    let record = root.join(format!("{id}.json"));
    let deadline = Instant::now() + TIMEOUT;
    while !record.exists() {
        ensure!(
            host.0.try_wait()?.is_none() && Instant::now() < deadline,
            "host failed to start"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let sockets = PathBuf::from(if cfg!(windows) { "" } else { "/tmp" })
        .join(format!("rv-{}", socket.simple()));
    let connect = || -> Result<(LocalStream, Value)> {
        let mut stream = LocalStream::connect(sockets.join("control"))?;
        #[cfg(windows)]
        ensure!(stream.peer_pid()? == host.0.id());
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        send(&mut stream, json!([1, secret]))?;
        let hello = receive(&mut stream)?;
        ensure!(hello["run"]["terminal_id"] == json!(id));
        Ok((stream, hello))
    };
    let (mut stream, _) = connect()?;
    #[cfg(windows)]
    drop(guard);
    let mut command = CommandSpec::new(std::env::current_exe()?, temp.path()).with_args([
        "--ignored",
        "--exact",
        "terminal_fixture",
        "--nocapture",
    ]);
    let listener = if let Some(path) = helper {
        let server = tiny_http::Server::http("127.0.0.1:0").map_err(anyhow::Error::from_boxed)?;
        let port = server.server_addr().to_ip().unwrap().port();
        command
            .env
            .insert("REVERIE_TEST_HOOK".into(), path.to_str().unwrap().into());
        command
            .env
            .insert("REVERIE_HOOK_PORT".into(), port.to_string());
        command
            .env
            .insert("REVERIE_HOOK_TOKEN".into(), id.to_string());
        Some(server)
    } else {
        None
    };
    let config = json!({
        "terminal_id":id, "spawn_spec":TerminalSpawnSpec::new(command),
        "foreground":{"r":255,"g":255,"b":255},"background":{"r":0,"g":0,"b":0},
        "frontend_active":false,"window_visible":false
    });
    let session = helper.map(|_| bridge::session(session_id));
    let (registration, targets) = match &session {
        Some(session) => (json!({"bridge":session}), bridge::upstream(session)?),
        None => (json!({}), json!({})),
    };
    send(&mut stream, json!({"Start":[config,registration,targets]}))?;
    let started = receive(&mut stream)?;
    let pid = &started["Started"]["pid"];
    ensure!(pid.is_number());
    await_marker(temp.path(), "ready", "ready for reconnect")?;
    let mut bridge = if let Some(session) = &session {
        let mut child = bridge::launch(executable, session, &sockets)?;
        bridge::check(&mut child, 1)?;
        Some(child)
    } else {
        None
    };
    drop(stream);
    disconnected()?;

    let (mut stream, hello) = connect()?;
    ensure!(&hello["run"]["pid"] == pid);
    let targets = match &session {
        Some(session) => bridge::upstream(session)?,
        None => json!({}),
    };
    send(&mut stream, json!({"Recover":targets}))?;
    send(
        &mut stream,
        json!({"Input":{"bytes":b"second viewer\r","request_id":2}}),
    )?;
    if let Some(server) = listener {
        let mut request = server
            .recv_timeout(TIMEOUT)?
            .ok_or_else(|| anyhow::anyhow!("missing installed hook request"))?;
        ensure!(
            request.method() == &tiny_http::Method::Post
                && request.url() == format!("/hooks/codex/{id}")
        );
        let body: Value = serde_json::from_reader(request.as_reader())?;
        ensure!(body == json!({"pid": pid, "input": "second viewer"}));
        request.respond(tiny_http::Response::empty(204))?;
    }
    await_marker(temp.path(), "received", "second viewer")?;
    let deadline = Instant::now() + TIMEOUT;
    while receive(&mut stream)?["Title"] != format!("reply-{pid}") {
        ensure!(Instant::now() < deadline, "missing child output");
    }
    if let Some(child) = bridge.as_mut() {
        bridge::check(child, 2)?;
    }
    eprintln!("Reattached to PID {pid} and received its reply");
    send(&mut stream, json!({"Stop":{"force":false}}))?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = host.0.try_wait()? {
            ensure!(status.success(), "host failed: {status}");
            break;
        }
        ensure!(Instant::now() < deadline, "host did not exit");
        thread::sleep(Duration::from_millis(10));
    }
    let receipt: Value = serde_json::from_slice(&fs::read(record)?)?;
    ensure!(receipt["run"]["exit"].is_boolean());
    #[cfg(windows)]
    ensure!(reverie_core::pty::windows::job_empty(id));
    Ok(())
}
