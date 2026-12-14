//! A replaceable subscription to an independently owned terminal. RPC replies
//! are correlated here, never on the UI thread or inside the PTY reader.
use reverie_core::local_ipc::LocalStream;
use std::collections::HashMap;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

use anyhow::{Context, Result};
use crossbeam_channel::{Sender, bounded};
use tauri::ipc::{Channel, InvokeResponseBody};

use crate::terminal::{
    engine::{EngineCommand, EngineEvent},
    host,
};

type Sink = Channel<InvokeResponseBody>;

pub(super) struct Link {
    pub(super) ticket: Option<host::Ticket>,
    stream: Mutex<LocalStream>,
    writer: Mutex<Option<tokio::sync::mpsc::Sender<Batch>>>,
    pub(super) view: Mutex<super::remote::View>,
    next: AtomicU64,
    replies: Mutex<HashMap<u64, Sender<EngineEvent>>>,
}

impl Link {
    pub fn new(connection: &host::Connection, sink: Option<Sink>) -> Result<Self> {
        let run = &connection.hello.run;
        let mut link =
            Self::from_stream(connection.stream.try_clone()?, sink, (run.cols, run.rows));
        link.ticket = Some(connection.ticket.clone());
        Ok(link)
    }

    pub(super) fn from_stream(stream: LocalStream, sink: Option<Sink>, grid: (u16, u16)) -> Self {
        Self {
            ticket: None,
            stream: Mutex::new(stream),
            writer: Mutex::default(),
            view: Mutex::new(super::remote::View::new(sink, grid)),
            next: AtomicU64::new(1),
            replies: Mutex::default(),
        }
    }

    pub fn send(&self, cmd: EngineCommand) -> Result<()> {
        let writer = self.writer.lock().unwrap();
        if let Some(queue) = writer.as_ref() {
            return queue
                .try_send(Batch::local(vec![cmd]))
                .map_err(|_| anyhow::anyhow!("host writer unavailable"));
        }
        host::send_command(&mut self.stream.lock().unwrap(), &cmd)
    }

    pub fn disconnect(&self) {
        self.view.lock().unwrap().disconnect();
        let _ = self
            .stream
            .lock()
            .unwrap()
            .shutdown(std::net::Shutdown::Both);
        self.replies.lock().unwrap().clear();
    }

    pub fn replace(&self, connection: &host::Connection) -> Result<()> {
        self.replies.lock().unwrap().clear();
        let mut writer = self.writer.lock().unwrap();
        writer.take();
        *self.stream.lock().unwrap() = connection.stream.try_clone()?;
        Ok(())
    }

    pub fn next_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub fn frame(&self, bytes: Vec<u8>) {
        let mut view = self.view.lock().unwrap();
        if let Some((sink, bytes)) = view.route(bytes) {
            drop(view);
            let _ = sink.send(InvokeResponseBody::Raw(bytes));
        }
    }

    pub fn request(&self, cmd: impl FnOnce(u64) -> EngineCommand) -> Result<EngineEvent> {
        self.begin(cmd)?()
    }

    // Hold the controller lock through enqueue only. The monitor must remain
    // free to deliver frames while we wait for a write or history response.
    pub fn begin(
        &self,
        cmd: impl FnOnce(u64) -> EngineCommand,
    ) -> Result<impl FnOnce() -> Result<EngineEvent> + '_> {
        let id = self.next_id();
        let (tx, rx) = bounded(1);
        self.replies.lock().unwrap().insert(id, tx);
        if let Err(error) = self.send(cmd(id)) {
            self.replies.lock().unwrap().remove(&id);
            return Err(error);
        }
        Ok(move || {
            let result = rx
                .recv_timeout(Duration::from_secs(4))
                .context("session host did not acknowledge the request");
            self.replies.lock().unwrap().remove(&id);
            result
        })
    }

    pub fn reply(&self, id: u64, event: EngineEvent) {
        let reply = self.replies.lock().unwrap().remove(&id);
        if let Some(reply) = reply {
            let _ = reply.try_send(event);
        } else if matches!(event, EngineEvent::Rows { .. }) {
            self.view.lock().unwrap().barrier(id);
        }
    }
}

pub(super) struct Batch {
    pub commands: Vec<EngineCommand>,
    pub current: Option<Box<dyn FnOnce() -> bool + Send>>,
}

impl Batch {
    pub fn local(commands: Vec<EngineCommand>) -> Self {
        Self {
            commands,
            current: None,
        }
    }
}

impl Link {
    // Once a device watches this stream, every producer uses one FIFO until
    // host replacement. A batch is indivisible, including its resize marker.
    pub fn start_writer(&self) -> Result<()> {
        let mut writer = self.writer.lock().unwrap();
        if writer.is_some() {
            return Ok(());
        }
        let mut stream = self.stream.lock().unwrap().try_clone()?;
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Batch>(32);
        std::thread::Builder::new()
            .name("terminal-writer".into())
            .spawn(move || {
                while let Some(batch) = rx.blocking_recv() {
                    if batch.current.is_some_and(|check| !check()) {
                        continue;
                    }
                    for cmd in batch.commands {
                        if host::send_command(&mut stream, &cmd).is_err() {
                            let _ = stream.shutdown(std::net::Shutdown::Both);
                            return;
                        }
                    }
                }
            })?;
        *writer = Some(tx);
        Ok(())
    }

    pub fn queue(&self) -> Option<tokio::sync::mpsc::Sender<Batch>> {
        self.writer.lock().unwrap().clone()
    }

    pub fn pending(self: &std::sync::Arc<Self>, id: u64) -> Pending {
        let (tx, rx) = bounded(1);
        self.replies.lock().unwrap().insert(id, tx);
        Pending {
            link: self.clone(),
            id,
            rx,
        }
    }
}

pub(super) struct Pending {
    link: std::sync::Arc<Link>,
    id: u64,
    rx: crossbeam_channel::Receiver<EngineEvent>,
}

impl Pending {
    pub fn wait(self) -> Result<EngineEvent, device_link::Error> {
        self.rx
            .recv_timeout(Duration::from_secs(4))
            .map_err(|_| device_link::Error::Timeout)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.link.replies.lock().unwrap().remove(&self.id);
    }
}
