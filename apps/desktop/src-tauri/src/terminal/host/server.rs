//! Session process. The desktop may come and go. Only the Stop command
//! terminates a running terminal. The control socket accepts one owner at a time.
use super::super::engine::{EngineCommand, EngineEvent, run_engine_with_spawn};
use super::super::ingress::{HostIngress, Registration};
use super::protocol::{self, Bind, Hello, VERSION, receive, send};
use super::registry::{Ticket, private_dir};
use anyhow::{Context, Result, ensure};
use crossbeam_channel::{Receiver, Sender, bounded};
use reverie_core::local_ipc::{LocalListener, LocalStream};
#[cfg(unix)]
use std::fs;
use std::io::{self, BufWriter};
use std::net::Shutdown;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

struct Subscriber {
    outbound: Sender<EngineEvent>,
    stream: LocalStream,
}
struct State {
    root: PathBuf,
    ticket: Ticket,
    viewer: Option<Subscriber>,
    title: Option<String>,
    launched: bool,
}

impl State {
    fn publish(&mut self, event: EngineEvent) {
        let mut save = false;
        let run = &mut self.ticket.run;
        match &event {
            EngineEvent::Started { pid } => {
                debug_assert_eq!(run.pid, *pid);
                self.launched = true;
            }
            EngineEvent::Title(title) => self.title = Some(title.clone()),
            EngineEvent::Exited(exit) => {
                run.exit = Some(exit.child_success);
                save = true;
            }
            EngineEvent::Failed(_) => {
                if !self.launched {
                    // A reserved id is not a resumable CLI conversation.
                    run.injected_native_id = None;
                }
                run.exit = Some(false);
                save = true;
            }
            _ => {}
        }
        if save {
            if let Err(err) = self.ticket.persist(&self.root) {
                eprintln!("[session-host] cannot update run evidence: {err}");
            }
        }
        if let Some(viewer) = &self.viewer {
            if viewer.outbound.try_send(event).is_err() {
                // Never stall the PTY on a stopped reader or drop a diff and
                // keep streaming partial frames. A new connection seeds Full.
                let _ = viewer.stream.shutdown(Shutdown::Both);
                self.viewer = None;
            }
        }
    }
}

fn write_events(socket: LocalStream, events: Receiver<EngineEvent>) {
    let mut w = BufWriter::new(&socket);
    for event in events {
        if protocol::send_event(&mut w, &event).is_err()
            || matches!(event, EngineEvent::Exited(_) | EngineEvent::Failed(_))
        {
            break;
        }
    }
    let _ = socket.shutdown(Shutdown::Both);
}

struct Server {
    ingress: HostIngress,
    registration: Option<Registration>,
    state: Arc<Mutex<State>>,
    commands: Sender<EngineCommand>,
    engine: Option<Receiver<EngineCommand>>,
}

impl Server {
    fn serve(&mut self, mut stream: LocalStream) -> Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let (version, token): (u32, Uuid) = receive(&mut stream)?;
        let hello = {
            let state = self.state.lock().unwrap();
            ensure!(
                version == VERSION && token == state.ticket.secret,
                "invalid owner"
            );
            Hello {
                version: VERSION,
                run: state.ticket.run.clone(),
                endpoints: self.ingress.endpoints(),
                registration: self.registration.clone(),
                title: state.title.clone(),
            }
        };
        send(&mut stream, &hello)?;
        if hello.run.exit.is_some() {
            return Ok(());
        }
        let bind: Bind = receive(&mut stream)?;
        stream.set_read_timeout(None)?;
        let config = match bind {
            Bind::Start(config, registration, targets) => {
                ensure!(
                    self.engine.is_some() && config.terminal_id == hello.run.terminal_id,
                    "run already started"
                );
                self.ingress.attach(registration.clone(), targets);
                self.registration = Some(registration);
                Some(config)
            }
            Bind::Recover(targets) => {
                let registration = self.registration.clone().context("host never started")?;
                self.ingress.attach(registration, targets);
                None
            }
        };
        let (tx, rx) = bounded(32);
        let output = stream.try_clone()?;
        {
            let mut state = self.state.lock().unwrap();
            if state.ticket.run.exit.is_some() {
                return Ok(());
            }
            state.viewer = Some(Subscriber {
                outbound: tx,
                stream: stream.try_clone()?,
            });
        }
        let writer = thread::spawn(move || write_events(output, rx));
        if let Some(config) = config {
            let state = self.state.clone();
            let commands = self.engine.take().unwrap();
            #[cfg(target_os = "macos")]
            let managed = self.registration.as_ref().is_some_and(|r| r.codex_wake);
            thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    #[cfg(target_os = "macos")]
                    let (config, _server) = {
                        let mut config = config;
                        let server = if managed {
                            let dir = state.lock().unwrap().ticket.socket_dir();
                            crate::codex_session::Server::start(
                                &mut config.spawn_spec.command,
                                &dir,
                            )
                            .map_err(|err| {
                                eprintln!(
                                    "[reverie-bridge] Codex managed launch unavailable: {err}"
                                )
                            })
                            .ok()
                        } else {
                            None
                        };
                        (config, server)
                    };
                    let _ = run_engine_with_spawn(
                        *config,
                        commands,
                        |id, spec| {
                            let dir = state.lock().unwrap().ticket.socket_dir();
                            super::launch::spawn(id, spec, &dir, |pid, birth| {
                                let mut state = state.lock().unwrap();
                                state.ticket.run.pid = Some(pid);
                                state.ticket.run.child_started = Some(birth);
                                state.ticket.persist_launch(&state.root)
                            })
                        },
                        |event| state.lock().unwrap().publish(event),
                    );
                }));
                if result.is_err() {
                    state
                        .lock()
                        .unwrap()
                        .publish(EngineEvent::Failed("terminal worker panicked".into()));
                }
            });
        }
        while let Ok(cmd) = receive::<EngineCommand>(&mut stream) {
            if let EngineCommand::Resize { cols, rows, .. } = &cmd {
                let mut state = self.state.lock().unwrap();
                state.ticket.run.cols = *cols;
                state.ticket.run.rows = *rows;
            }
            if self.commands.send(cmd).is_err() {
                break;
            }
        }
        self.state.lock().unwrap().viewer = None;
        self.ingress.detach();
        let _ = self.commands.send(EngineCommand::SetFrontendActive(false));
        let _ = writer.join();
        Ok(())
    }
}

struct SocketDir(PathBuf);
#[cfg(unix)]
impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("control"));
        let _ = fs::remove_dir(&self.0);
    }
}

// Read credentials exclusively from the bootstrap pipe, before Tauri, logging,
// CLI detection or window initialization. No launch material goes into argv.
pub fn run() -> Result<()> {
    #[cfg(windows)]
    let _installer_guard = super::windows_image::host_guard()?;
    let (root, mut ticket): (PathBuf, Ticket) = receive(&mut io::stdin().lock())?;
    private_dir(&root)?;
    ticket.host_pid = std::process::id();
    ticket.gated = true;
    let _lock = ticket.lock(&root)?;
    let dir = SocketDir(ticket.socket_dir());
    #[cfg(unix)]
    private_dir(&dir.0)?;
    let listener = LocalListener::bind(ticket.socket())?;
    let ingress = HostIngress::bind(&dir.0)?;
    ticket.persist(&root)?;
    let (commands, engine) = bounded(256);
    let mut server = Server {
        ingress,
        commands,
        engine: Some(engine),
        registration: None,
        state: Arc::new(Mutex::new(State {
            root,
            ticket,
            viewer: None,
            title: None,
            launched: false,
        })),
    };
    // The desktop connected through a private directory. Only wait for an
    // initial launch for a bounded interval in case the parent died first.
    let prepared = std::time::Instant::now();
    listener.set_nonblocking(true)?;
    loop {
        if server.state.lock().unwrap().ticket.run.exit.is_some() {
            break;
        }
        if server.engine.is_some() && prepared.elapsed() > Duration::from_secs(10) {
            server
                .state
                .lock()
                .unwrap()
                .publish(EngineEvent::Failed("launch abandoned".into()));
            break;
        }
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false)?;
                let _ = server.serve(socket);
                if server.engine.is_some() {
                    server
                        .state
                        .lock()
                        .unwrap()
                        .publish(EngineEvent::Failed("launch cancelled".into()));
                    break;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(if server.engine.is_some() {
                    5
                } else {
                    100
                }));
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}
