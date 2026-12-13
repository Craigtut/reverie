//! Local owner-side session transport. A control connection is replaceable,
//! but a host can launch its agent exactly once.
#[cfg_attr(windows, path = "launch_windows.rs")]
mod launch;
mod protocol;
#[cfg(unix)]
pub(crate) use launch::{GATE_ARG, exec_after_release};
mod discovery;
mod registry;
mod server;
#[cfg(windows)]
pub(crate) mod windows_image;

use super::engine::{EngineConfig, EngineEvent};
use super::ingress::{Registration, Targets};
use anyhow::{Context, Result, bail, ensure};
pub use discovery::{discover, inventory, read_record};
pub(crate) use protocol::VERSION;
use protocol::{Bind, Hello, receive, send};
pub use registry::{Run, Ticket};
use reverie_core::local_ipc::LocalStream;
pub use server::run;
use std::fs::{self, File};
use std::io::BufReader;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const ARG: &str = "--reverie-session-host";
const TIMEOUT: Duration = Duration::from_secs(5);

pub struct Owner {
    pub root: PathBuf,
    _lock: File,
}

impl Owner {
    pub fn open(data: &Path) -> Result<Option<Self>> {
        fs::create_dir_all(data)?;
        let root = data.join("session-hosts");
        registry::private_dir(&root)?;
        let file = crate::session_files::lock_file(&root.join("owner.lock"), true)?;
        // A Tauri relaunch spawns the new process just before the old one
        // exits. Give it a moment to release ownership.
        let deadline = Instant::now() + Duration::from_millis(750);
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(25))
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    File::create(root.join("show"))?;
                    return Ok(None);
                }
                Err(err) => {
                    return Err(err)
                        .context("Another Reverie instance already manages this workspace");
                }
            }
        }
        #[cfg(windows)]
        windows_image::reap(&root);
        Ok(Some(Self { root, _lock: file }))
    }
    pub fn quitting(&self) -> bool {
        self.root.join("quit").exists()
    }
    pub fn begin_quit(&self) -> Result<()> {
        File::create(self.root.join("quit"))?.sync_all()?;
        Ok(())
    }
    pub fn verify_stopped(&self) -> Result<()> {
        for ticket in inventory(&self.root)? {
            ensure!(
                ticket.settled(&self.root),
                "Reverie could not confirm a session stopped. Retry Quit after reconnecting."
            );
        }
        Ok(())
    }
    pub fn finish_quit(&self) -> Result<()> {
        if self.quitting() {
            fs::remove_file(self.root.join("quit"))?;
        }
        Ok(())
    }
}

pub struct Connection {
    pub stream: LocalStream,
    pub ticket: Ticket,
    pub hello: Hello,
}

impl Connection {
    pub fn prepare(root: &Path, run: Run) -> Result<Self> {
        let mut ticket = Ticket {
            run,
            host_pid: 0,
            gated: true,
            secret: Uuid::new_v4(),
            socket_id: Uuid::new_v4(),
        };
        ensure!(
            !ticket.record(root).try_exists()? && !ticket.launch_record(root).try_exists()?,
            "terminal identity already reserved"
        );
        #[cfg(windows)]
        let (mut command, _installer_guard) =
            windows_image::command(root, &std::env::current_exe()?, ARG)?;
        #[cfg(unix)]
        let mut command = Command::new(std::env::current_exe()?);
        #[cfg(unix)]
        command.arg(ARG);
        command
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // The host must not share a foreground group or a desktop stdio pipe.
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000 | 0x0000_0200); // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        let mut child = command.spawn().context("cannot start session host")?;
        ticket.host_pid = child.id();
        let mut bootstrap = child.stdin.take().context("no host bootstrap pipe")?;
        let waiter = thread::spawn(move || child.wait());
        send(&mut bootstrap, &(root, &ticket))?;
        drop(bootstrap);
        let deadline = Instant::now() + TIMEOUT;
        while !ticket.record(root).exists() {
            if Instant::now() >= deadline || waiter.is_finished() {
                bail!("session host did not initialize")
            }
            thread::sleep(Duration::from_millis(5));
        }
        Self::connect(ticket)
    }

    pub fn connect(ticket: Ticket) -> Result<Self> {
        #[cfg(unix)]
        registry::check_private_dir(&ticket.socket_dir())?;
        let mut stream =
            LocalStream::connect(ticket.socket()).context("session host unavailable")?;
        launch::verify_peer(&stream, ticket.host_pid)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        send(&mut stream, &(VERSION, ticket.secret))?;
        let hello: Hello = receive(&mut stream)?;
        ensure!(
            hello.version == VERSION
                && hello.run.terminal_id == ticket.run.terminal_id
                && hello.run.session_id == ticket.run.session_id
                && hello.run.started_ms == ticket.run.started_ms
                && ticket.run.pid.is_none_or(|pid| Some(pid) == hello.run.pid)
                && ticket
                    .run
                    .child_started
                    .as_ref()
                    .is_none_or(|birth| Some(birth) == hello.run.child_started.as_ref()),
            "incompatible session host"
        );
        Ok(Self {
            stream,
            ticket,
            hello,
        })
    }

    pub fn start(
        &mut self,
        config: EngineConfig,
        registration: Registration,
        targets: Targets,
    ) -> Result<()> {
        send(
            &mut self.stream,
            &Bind::Start(Box::new(config), registration, targets),
        )?;
        match protocol::read_event(&mut self.stream)? {
            EngineEvent::Started { pid } => {
                self.hello.run.pid = pid;
                self.ticket.run.pid = pid;
            }
            EngineEvent::Failed(message) => bail!("{message}"),
            _ => bail!("session host did not confirm startup"),
        }
        self.stream.set_read_timeout(None)?;
        Ok(())
    }

    pub fn recover(&mut self, targets: Targets) -> Result<()> {
        ensure!(
            self.hello.registration.is_some(),
            "session launch was interrupted"
        );
        send(&mut self.stream, &Bind::Recover(targets))?;
        self.stream.set_read_timeout(None)?;
        Ok(())
    }

    pub fn events(self, mut handle: impl FnMut(EngineEvent)) -> Result<()> {
        let mut reader = BufReader::new(self.stream);
        loop {
            let event = protocol::read_event(&mut reader)?;
            let done = matches!(&event, EngineEvent::Exited(_) | EngineEvent::Failed(_));
            handle(event);
            if done {
                return Ok(());
            }
        }
    }
}

pub fn send_command(
    stream: &mut LocalStream,
    command: &super::engine::EngineCommand,
) -> Result<()> {
    send(stream, command)
}
