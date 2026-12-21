//! A private Codex app server per managed terminal. The session host owns
//! its lifetime. The desktop can request a turn on the hook-bound thread
//! without touching the terminal editor or answering an approval.
use anyhow::{Context, Result, bail, ensure};
use reverie_core::{
    ConnectionService, WorkspaceService,
    agents::CommandSpec,
    connection_service::{WakeDriver, WakeResult},
};
use serde_json::{Value, json};
use std::{
    io::ErrorKind,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};
use uuid::Uuid;

const SOCKET: &str = "codex.sock";
const TIMEOUT: Duration = Duration::from_millis(650);

struct Client(WebSocket<UnixStream>);
impl Client {
    fn open(path: &Path) -> Result<Self> {
        let stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let (ws, _) = tungstenite::client("ws://localhost/", stream)?;
        let mut client = Self(ws);
        let init = client.call(
            "initialize",
            json!({"clientInfo":{"name":"reverie_session","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        // Require the managed terminal baseline. Validate runtime capabilities
        // on the bound thread rather than dropping support at every minor update.
        ensure!(
            init["userAgent"]
                .as_str()
                .and_then(|s| s.strip_prefix("reverie_session/0."))
                .and_then(|v| v.split_once('.'))
                .and_then(|(minor, _)| minor.parse::<u32>().ok())
                .is_some_and(|minor| minor >= 177),
            "Unverified Codex app-server version"
        );
        client
            .0
            .send(Message::text(r#"{"method":"initialized"}"#))?;
        Ok(client)
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.0.send(Message::text(
            json!({"id":1,"method":method,"params":params}).to_string(),
        ))?;
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if let Message::Text(raw) = self.0.read()? {
                let mut frame: Value = serde_json::from_str(&raw)?;
                ensure!(
                    frame.get("id").is_none() || frame.get("method").is_none(),
                    "Unexpected server request"
                );
                if frame["id"] == 1 {
                    return frame
                        .get_mut("result")
                        .map(Value::take)
                        .context("Codex rejected request");
                }
            }
        }
        bail!("Codex request timed out")
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.close(None);
    }
}

pub(crate) struct Server(Child, PathBuf);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
    }
}

// A remote resume rejects TUI permission flags. Move only the adapter's
// launch policy to the private server. A failed start keeps the original argv.
fn resume_args(args: &[String], command: &mut Command) -> Result<Vec<String>> {
    if args.first().map(String::as_str) != Some("resume") {
        return Ok(args.to_owned());
    }
    let mut out = Vec::new();
    let mut input = args.iter();
    while let Some(arg) = input.next() {
        match arg.as_str() {
            "--dangerously-bypass-approvals-and-sandbox" => {
                command.args([
                    "-c",
                    r#"approval_policy="never""#,
                    "-c",
                    r#"sandbox_mode="danger-full-access""#,
                ]);
            }
            "--ask-for-approval" | "--sandbox" => {
                let key = if arg == "--sandbox" {
                    "sandbox_mode"
                } else {
                    "approval_policy"
                };
                let value = input.next().context("Missing policy value")?;
                command
                    .arg("-c")
                    .arg(format!("{key}={}", toml_edit::Value::from(value.as_str())));
            }
            "--" => {
                out.push(arg.clone());
                out.extend(input.cloned());
                break;
            }
            "-c" | "--cd" | "--model" => {
                let value = input.next().context("Missing option value")?;
                if arg == "-c" && value.starts_with("approvals_reviewer=") {
                    command.arg(arg).arg(value);
                } else {
                    out.extend([arg.clone(), value.clone()]);
                }
            }
            _ => out.push(arg.clone()),
        }
    }
    Ok(out)
}

impl Server {
    pub(crate) fn start(spec: &mut CommandSpec, dir: &Path) -> Result<Self> {
        let path = dir.join(SOCKET);
        ensure!(!path.try_exists()?, "Socket already present");
        let url = format!("unix://{}", path.display());
        let mut command = Command::new(&spec.program);
        command
            .args(["app-server", "--listen", &url])
            .current_dir(&spec.cwd)
            .envs(&spec.env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let args = resume_args(&spec.args, &mut command)?;
        // Includes the trusted hook hashes and MCP server.
        for pair in args
            .windows(2)
            .take_while(|p| p[0] != "--")
            .filter(|p| p[0] == "-c")
        {
            command.args(pair);
        }
        let mut server = Self(command.spawn()?, path.clone());
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            ensure!(
                server.0.try_wait()?.is_none() && Instant::now() < deadline,
                "Codex app server unavailable"
            );
            match Client::open(&path) {
                Ok(mut client) => {
                    client.call("thread/loaded/list", json!({}))?;
                    break;
                }
                Err(e)
                    if e.downcast_ref::<std::io::Error>().is_some_and(|e| {
                        matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused)
                    }) =>
                {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(e) => return Err(e),
            }
        }
        spec.args = args;
        spec.args.splice(0..0, ["--remote".to_owned(), url]);
        Ok(server)
    }
}

struct CodexWake {
    path: PathBuf,
    session: Uuid,
    workspace: WorkspaceService,
}

pub(crate) fn attach(
    service: &ConnectionService,
    workspace: &WorkspaceService,
    session: Uuid,
    bridge: &Path,
) {
    service.attach_wake(
        session,
        Arc::new(CodexWake {
            path: bridge.with_file_name(SOCKET),
            session,
            workspace: workspace.clone(),
        }),
    );
}

fn user_thread(thread: &Value) -> bool {
    thread["threadSource"] == "user"
        && thread["ephemeral"] == false
        && thread["parentThreadId"].is_null()
}
impl CodexWake {
    fn start(&self, payload: &str, claim: &dyn Fn() -> bool) -> Result<WakeResult> {
        let snapshot = self.workspace.snapshot()?;
        let session = snapshot
            .sessions
            .iter()
            .find(|s| s.id == self.session && snapshot.can_run(s))
            .context("Inactive session")?;
        let Some(id) = session
            .native_session_ref
            .as_ref()
            .and_then(|r| r.session_id.as_deref())
        else {
            return Ok(WakeResult::Unavailable);
        };
        try_turn(&self.path, id, payload, claim)
    }
}
fn try_turn(path: &Path, id: &str, payload: &str, claim: &dyn Fn() -> bool) -> Result<WakeResult> {
    let mut client = Client::open(path)?;
    let list = client.call("thread/loaded/list", json!({}))?;
    let loaded = list["data"].as_array().context("Missing loaded threads")?;
    ensure!(
        list["nextCursor"].is_null() && loaded.iter().any(|v| v == id) && loaded.len() <= 8,
        "Ambiguous thread list"
    );
    for other in loaded.iter().filter(|v| *v != id) {
        let info = client.call("thread/read", json!({"threadId":other}))?;
        ensure!(!user_thread(&info["thread"]), "Multiple user threads");
    }
    let inventory = client.call(
        "mcpServerStatus/list",
        json!({"threadId":id,"serverName":"reverie_bridge"}),
    )?;
    ensure!(
        inventory["data"].as_array().is_some_and(|servers| servers
            .iter()
            .any(|s| s["name"] == "reverie_bridge"
                && s["runtimeStatus"] == "connected"
                && s["tools"]["inbox"].is_object())),
        "Inbox unavailable on the selected thread"
    );
    let info = client.call("thread/read", json!({"threadId":id}))?;
    let thread = &info["thread"];
    ensure!(thread["id"] == id && user_thread(thread), "Wrong thread");
    match thread["status"]["type"].as_str() {
        Some("active") => {
            if !thread["status"]["activeFlags"]
                .as_array()
                .is_some_and(Vec::is_empty)
            {
                return Ok(WakeResult::WaitingApproval);
            }
        }
        Some("idle") => {
            let turns = client.call(
                "thread/turns/list",
                json!({"threadId":id,"limit":1,"sortDirection":"desc","itemsView":"notLoaded"}),
            )?;
            let turns = turns["data"].as_array().context("Missing turn list")?;
            if turns.first().is_some_and(|t| t["status"] == "interrupted") {
                return Ok(WakeResult::Interrupted);
            }
        }
        _ => bail!("Thread unavailable"),
    }
    let params = json!({"threadId":id,"input":[],"toolOutput":{
        "name":"reverie_peer_mail","output":payload,"retain":true
    }});
    ensure!(claim(), "No longer eligible");
    // An RPC timeout after writing may still have started a turn.
    Ok(match client.call("turn/start", params) {
        Ok(result) if result["turn"]["id"].is_string() => WakeResult::HandedOff,
        _ => WakeResult::Uncertain,
    })
}
impl WakeDriver for CodexWake {
    fn available(&self) -> bool {
        self.path.exists()
    }
    fn try_start(&self, payload: &str, claim: &dyn Fn() -> bool) -> WakeResult {
        self.start(payload, claim)
            .unwrap_or(WakeResult::Unavailable)
    }
}

#[cfg(test)]
mod tests;
