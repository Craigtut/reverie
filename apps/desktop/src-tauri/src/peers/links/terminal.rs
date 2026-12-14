//! One push channel per mounted canvas. Only the WebView can advance the
//! frame window, acknowledge a rendered grid or renew a viewer lease.
use super::{super::Peers, DesktopLinks};
use device_link::PairingId;
use reverie_peer::{
    Frames, HistoryClient, Input, Run,
    link::{Operation, frame_header},
    terminal::{MAX_INPUT, valid_grid},
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tauri::{
    Manager, State, WebviewWindow,
    ipc::{Channel, InvokeResponseBody, Response},
};
use tokio::{
    runtime::Handle,
    sync::{Semaphore, mpsc, oneshot},
};

use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;
const CLOSED: &str = "offline";
const INVALID: &str = "invalid";
const STOPPED: &str = "unavailable";
const MAX_CANVASES: usize = 8;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Target {
    pub(super) viewer_epoch: u32,
    pub(super) pairing: Uuid,
    pub(super) owner: Uuid,
    pub(super) connection: Uuid,
    pub(super) run: Run,
    pub(super) attachment: Uuid,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Action {
    Received {
        generation: Option<u32>,
    },
    Input {
        generation: u32,
        text: String,
    },
    Paste {
        generation: u32,
        text: String,
    },
    Resize {
        generation: u32,
        cols: u16,
        rows: u16,
    },
    Renew,
    Release,
}

type Request = (u32, Action, oneshot::Sender<()>);
struct Slot {
    target: Target,
    input: mpsc::Sender<Request>,
    history: OnceLock<HistoryClient>,
    read: Arc<Semaphore>,
}
struct Entry {
    slot: Arc<Slot>,
    // Removing the entry cancels even an opening or stalled attachment.
    _cancel: oneshot::Sender<()>,
}
type Registry = Arc<Mutex<HashMap<Uuid, Entry>>>;

pub(super) struct Terminals {
    runtime: Handle,
    entries: Registry,
}

impl Terminals {
    pub(super) fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            entries: Registry::default(),
        }
    }

    pub(super) fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }

    pub(super) fn remove(&self, pairing: Uuid) {
        self.entries
            .lock()
            .unwrap()
            .retain(|_, entry| entry.slot.target.pairing != pairing);
    }

    fn slot(&self, target: Target) -> Result<Arc<Slot>> {
        self.entries
            .lock()
            .unwrap()
            .get(&target.attachment)
            .filter(|e| e.slot.target == target)
            .map(|e| e.slot.clone())
            .ok_or(CLOSED)
    }

    pub(super) fn submit(
        &self,
        target: Target,
        sequence: u32,
        action: Action,
    ) -> Result<oneshot::Receiver<()>> {
        match &action {
            Action::Input { text, .. } | Action::Paste { text, .. }
                if !(1..=MAX_INPUT).contains(&text.len()) =>
            {
                return Err(INVALID);
            }
            Action::Resize { cols, rows, .. } if !valid_grid(*cols, *rows) => return Err(INVALID),
            _ => {}
        }
        let (reply, done) = oneshot::channel();
        let slot = self.slot(target)?;
        if sequence == 0 && matches!(action, Action::Release) && slot.history.get().is_none() {
            // Unmounted before the stream opened. Do not queue a release
            // behind a same-run wait that could claim the host much later.
            let mut entries = self.entries.lock().unwrap();
            if entries
                .get(&target.attachment)
                .is_some_and(|e| Arc::ptr_eq(&e.slot, &slot))
            {
                entries.remove(&target.attachment);
                let _ = reply.send(());
                return Ok(done);
            }
            return Err(CLOSED);
        }
        slot.input
            .try_send((sequence, action, reply))
            .map_err(|_| CLOSED)?;
        Ok(done)
    }

    pub(super) async fn history(
        &self,
        target: Target,
        generation: u32,
        start: u64,
        count: u32,
    ) -> Result<Vec<u8>> {
        let slot = self.slot(target)?;
        let client = slot.history.get().ok_or(CLOSED)?.clone();
        let permit = slot.read.clone().try_acquire_owned().map_err(|_| "busy")?;
        let frame = self
            .runtime
            .spawn(async move {
                let _permit = permit;
                client.rows_for(generation, start, count).await
            })
            .await
            .map_err(|_| CLOSED)?
            .map_err(|_| CLOSED)?;
        if !Arc::ptr_eq(&slot, &self.slot(target)?) {
            return Err(CLOSED);
        }
        Ok(frame.bytes().to_vec())
    }
}

impl DesktopLinks {
    // A live connection with a closed attachment indicates a terminal-only
    // stop (including local takeover). Retrying requires an explicit gesture.
    fn terminal_error(&self, target: Target) -> &'static str {
        let id = PairingId::from_bytes(*target.pairing.as_bytes());
        if self
            .sessions
            .as_ref()
            .and_then(|s| s.viewer(id))
            .and_then(|v| v.session())
            .is_some_and(|s| s.connection() == target.connection && s.connected())
        {
            STOPPED
        } else {
            CLOSED
        }
    }

    pub(super) fn open_terminal(
        &self,
        target: Target,
        cols: u16,
        rows: u16,
        push: impl Fn(Vec<u8>) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        if target.attachment.is_nil() || !valid_grid(cols, rows) {
            return Err(INVALID);
        }
        let id = PairingId::from_bytes(*target.pairing.as_bytes());
        let viewer = self
            .sessions
            .as_ref()
            .and_then(|s| s.viewer(id))
            .ok_or(CLOSED)?;
        let session = viewer
            .offered_run(target.owner, target.connection, target.run)
            .ok_or(STOPPED)?;
        let (input, requests) = mpsc::channel(1);
        let (cancel, cancelled) = oneshot::channel();
        let slot = Arc::new(Slot {
            target,
            input,
            history: OnceLock::new(),
            read: Arc::new(Semaphore::new(1)),
        });
        let entries = self.terminals.entries.clone();
        {
            let mut entries = entries.lock().unwrap();
            if entries.len() >= MAX_CANVASES || entries.contains_key(&target.attachment) {
                return Err("busy");
            }
            entries.insert(
                target.attachment,
                Entry {
                    slot: slot.clone(),
                    _cancel: cancel,
                },
            );
        }
        let opening = session.attach(target.run, cols, rows);
        self.terminals.runtime.spawn(async move {
            let work = async {
                let (input, frames) = opening.await.map_err(|_| CLOSED)?;
                slot.history.set(input.history()).map_err(|_| INVALID)?;
                pump(input, frames, requests, &push).await
            };
            tokio::select! {
                biased;
                _ = cancelled => {},
                _ = work => {},
            }
            {
                let mut entries = entries.lock().unwrap();
                if entries
                    .get(&target.attachment)
                    .is_some_and(|e| Arc::ptr_eq(&e.slot, &slot))
                {
                    entries.remove(&target.attachment);
                }
            }
            // These two local end markers cannot be valid terminal frames.
            let _ = push(if session.connected() {
                vec![0]
            } else {
                Vec::new()
            });
        });
        Ok(())
    }
}

async fn pump(
    mut input: Input,
    mut frames: Frames,
    mut requests: mpsc::Receiver<Request>,
    push: &impl Fn(Vec<u8>) -> Result<()>,
) -> Result<()> {
    let mut next = 0u32;
    let mut applied = None;
    loop {
        // Preserve a partially read frame across input, resize and renewal.
        let mut read = std::pin::pin!(frames.next());
        let mut pending = None;
        let deadline = tokio::time::sleep(Duration::from_secs(6));
        tokio::pin!(deadline);
        loop {
            let (sequence, action, reply) = tokio::select! {
                result = &mut read, if pending.is_none() => {
                    let frame = result.map_err(|_| CLOSED)?;
                    pending = Some(frame_header(frame.bytes()).map_err(|_| INVALID)?);
                    push(frame.bytes().to_vec())?;
                    deadline.as_mut().reset(tokio::time::Instant::now()+Duration::from_secs(6));
                    continue;
                }
                _ = &mut deadline, if pending.is_some() => return Err(CLOSED),
                request = requests.recv() => request.ok_or(CLOSED)?,
            };
            if sequence != next || reply.is_closed() {
                return Err(CLOSED);
            }
            next = next.checked_add(1).ok_or(CLOSED)?;
            let (op, text) = match action {
                Action::Received { generation } => {
                    let (sent, full) = pending.take().ok_or(INVALID)?;
                    if let Some(rendered) = generation {
                        if sent != rendered {
                            return Err(INVALID);
                        }
                        if full && applied != Some(sent) {
                            input.applied(sent).await.map_err(|_| CLOSED)?;
                            applied = Some(sent);
                        }
                    }
                    reply.send(()).map_err(|_| CLOSED)?;
                    break;
                }
                Action::Input { generation, text } if applied == Some(generation) => {
                    (Operation::Input, text)
                }
                Action::Paste { generation, text } if applied == Some(generation) => {
                    (Operation::Paste, text)
                }
                Action::Resize {
                    generation,
                    cols,
                    rows,
                } if applied == Some(generation) => {
                    applied = None;
                    (Operation::Resize { cols, rows }, String::new())
                }
                Action::Renew => (Operation::Renew, String::new()),
                Action::Release => (Operation::Release, String::new()),
                _ => return Err(INVALID),
            };
            input.send(op, &text).await.map_err(|_| CLOSED)?;
            reply.send(()).map_err(|_| CLOSED)?;
            if op == Operation::Release {
                return Ok(());
            }
        }
    }
}

fn check(state: &super::super::Connections, target: Target) -> Result<()> {
    if state.closed || target.viewer_epoch != state.viewer_epoch {
        return Err(CLOSED);
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn device_link_terminal_open<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    peers: State<'_, Peers>,
    target: Target,
    cols: u16,
    rows: u16,
    frames: Channel<InvokeResponseBody>,
) -> Result<()> {
    let state = peers.main(&window).map_err(|_| CLOSED)?;
    check(&state, target)?;
    window
        .try_state::<DesktopLinks>()
        .ok_or(CLOSED)?
        .open_terminal(target, cols, rows, move |bytes| {
            frames
                .send(InvokeResponseBody::Raw(bytes))
                .map_err(|_| CLOSED)
        })
}

#[tauri::command]
pub(crate) async fn device_link_terminal_action<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    peers: State<'_, Peers>,
    target: Target,
    sequence: u32,
    action: Action,
) -> Result<()> {
    let links = window.try_state::<DesktopLinks>().ok_or(CLOSED)?;
    let done = {
        let state = peers.main(&window).map_err(|_| CLOSED)?;
        check(&state, target)?;
        links
            .terminals
            .submit(target, sequence, action)
            .map_err(|error| {
                if error == CLOSED {
                    links.terminal_error(target)
                } else {
                    error
                }
            })?
    };
    done.await.map_err(|_| links.terminal_error(target))
}

#[tauri::command]
pub(crate) async fn device_link_terminal_history<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    peers: State<'_, Peers>,
    target: Target,
    generation: u32,
    start: u64,
    count: u32,
) -> Result<Response> {
    {
        let state = peers.main(&window).map_err(|_| CLOSED)?;
        check(&state, target)?;
    }
    let links = window.try_state::<DesktopLinks>().ok_or(CLOSED)?;
    crate::crash_log::device_link::command(
        links.terminals.history(target, generation, start, count),
    )
    .await
    .map(Response::new)
}

#[cfg(all(test, feature = "device-link-loopback"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn close_before_first_poll_cancels_opening_without_sending_input() {
        let registry = Terminals::new(Handle::current());
        let state = super::super::super::Connections::default();
        let target = Target {
            viewer_epoch: 0,
            pairing: Uuid::new_v4(),
            owner: Uuid::new_v4(),
            connection: Uuid::new_v4(),
            attachment: Uuid::new_v4(),
            run: Run {
                session_id: Uuid::new_v4(),
                terminal_id: Uuid::new_v4(),
            },
        };
        let (input, mut queued) = mpsc::channel(1);
        let (cancel, mut stopped) = oneshot::channel();
        let slot = Arc::new(Slot {
            target,
            input,
            history: OnceLock::new(),
            read: Arc::new(Semaphore::new(1)),
        });
        registry.entries.lock().unwrap().insert(
            target.attachment,
            Entry {
                slot,
                _cancel: cancel,
            },
        );
        let stale = Target {
            viewer_epoch: 1,
            ..target
        };
        assert!(check(&state, stale).is_err());
        assert!(registry.submit(stale, 0, Action::Release).is_err());
        assert!(registry.slot(target).is_ok());
        registry
            .submit(target, 0, Action::Release)
            .unwrap()
            .await
            .unwrap();
        assert!(registry.slot(target).is_err());
        assert!(matches!(
            stopped.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        assert!(matches!(
            queued.try_recv(),
            Err(mpsc::error::TryRecvError::Disconnected)
        ));
    }
}
