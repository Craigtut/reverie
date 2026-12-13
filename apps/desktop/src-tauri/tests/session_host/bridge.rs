//! Keep the installed MCP executable mapped throughout a live upgrade.
use super::{Host, Result, Value, ensure, json};
use reverie_core::{
    AgentKind, ConnectionService, InMemoryConnectionRepository, RegisteredSession, SessionAddress,
    SystemClock, local_ipc::LocalListener, serve_connection,
};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::{sync::Arc, thread};
use uuid::Uuid;

pub fn session(session_id: Uuid) -> RegisteredSession {
    RegisteredSession {
        session_id,
        secret: Uuid::new_v4().to_string(),
        address: SessionAddress {
            agent_kind: AgentKind::CodexCli,
            project_id: None,
            project_name: None,
            focus_id: Uuid::new_v4(),
            focus_title: "Trial".into(),
            session_title: "Installed bridge".into(),
        },
    }
}

pub fn upstream(session: &RegisteredSession) -> Result<Value> {
    #[cfg(windows)]
    let path = Path::new(&format!("rv-{}", Uuid::new_v4().simple())).join("bridge");
    #[cfg(unix)]
    let directory = tempfile::tempdir_in("/tmp")?;
    #[cfg(unix)]
    let path = directory.path().join("bridge");
    let listener = LocalListener::bind(&path)?;
    let service = Arc::new(ConnectionService::new(Arc::new(
        InMemoryConnectionRepository::new(),
    )));
    service.register_session(session.clone());
    thread::spawn(move || {
        #[cfg(unix)]
        let _directory = directory;
        let (socket, _) = listener.accept().unwrap();
        serve_connection(
            service,
            Arc::new(SystemClock),
            BufReader::new(socket.try_clone().unwrap()),
            socket,
        )
        .unwrap();
    });
    Ok(json!({"bridge_socket":path}))
}

pub fn launch(exe: &Path, session: &RegisteredSession, sockets: &Path) -> Result<Host> {
    let path = sockets.join("bridge");
    Ok(Host(
        Command::new(exe.with_file_name(format!("reverie-bridge{}", std::env::consts::EXE_SUFFIX)))
            .env("REVERIE_SESSION_ID", session.session_id.to_string())
            .env("REVERIE_SESSION_SECRET", &session.secret)
            .env("REVERIE_BRIDGE_SOCK", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    ))
}

pub fn check(helper: &mut Host, id: u32) -> Result<()> {
    let request = json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
        "params":{"name":"reverie.list_peers","arguments":{}}});
    writeln!(helper.0.stdin.as_mut().unwrap(), "{request}")?;
    let mut line = String::new();
    BufReader::new(helper.0.stdout.as_mut().unwrap()).read_line(&mut line)?;
    let response: Value = serde_json::from_str(&line)?;
    ensure!(
        response["id"] == id
            && response["result"]["isError"] == false
            && response["result"]["content"][0]["text"]
                .as_str()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                == Some(json!({"peers":[]})),
        "MCP call failed: {response}"
    );
    eprintln!("MCP request {id} succeeded through PID {}", helper.0.id());
    Ok(())
}
