//! Exercise the shipped process boundary with an isolated terminal and no WebView.
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

use anyhow::{Result, ensure};
use reverie_core::{CommandSpec, TerminalSpawnSpec, local_ipc::LocalStream};
use serde_json::{Value, json};
use uuid::Uuid;

const TIMEOUT: Duration = Duration::from_secs(8);

#[test]
#[ignore = "run as a child of the session host"]
fn terminal_fixture() {
    assert_eq!(std::env::var("REVERIE_TEST_CHILD").as_deref(), Ok("1"));
    fs::write("ready", "ready for reconnect").unwrap();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    fs::write("received", line.trim_end()).unwrap();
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
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("session-hosts");
    let id = Uuid::new_v4();
    let socket = Uuid::new_v4();
    let secret = Uuid::new_v4();
    let ticket = json!({
        "run":{"terminal_id":id, "session_id":Uuid::new_v4(), "cols":80, "rows":24, "started_ms":1},
        "host_pid":0, "gated":true, "secret":secret, "socket_id":socket
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_reverie-desktop"));
    command
        .arg("--reverie-session-host")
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
    let connect = || -> Result<(LocalStream, Value)> {
        let path = PathBuf::from(if cfg!(windows) { "" } else { "/tmp" })
            .join(format!("rv-{}", socket.simple()))
            .join("control");
        let mut stream = LocalStream::connect(path)?;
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
    let command = CommandSpec::new(std::env::current_exe()?, temp.path()).with_args([
        "--ignored",
        "--exact",
        "terminal_fixture",
        "--nocapture",
    ]);
    let config = json!({
        "terminal_id":id, "spawn_spec":TerminalSpawnSpec::new(command),
        "foreground":{"r":255,"g":255,"b":255},"background":{"r":0,"g":0,"b":0},
        "frontend_active":false,"window_visible":false
    });
    send(&mut stream, json!({"Start":[config,{},{}]}))?;
    let started = receive(&mut stream)?;
    let pid = &started["Started"]["pid"];
    ensure!(pid.is_number());
    await_marker(temp.path(), "ready", "ready for reconnect")?;
    drop(stream);

    let (mut stream, hello) = connect()?;
    ensure!(&hello["run"]["pid"] == pid);
    send(&mut stream, json!({"Recover":{}}))?;
    send(
        &mut stream,
        json!({"Input":{"bytes":b"second viewer\r","request_id":2}}),
    )?;
    await_marker(temp.path(), "received", "second viewer")?;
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
