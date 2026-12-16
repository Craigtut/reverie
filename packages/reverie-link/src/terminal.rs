//! Remote terminals a window has mounted: one push channel per canvas.
//! Only the WebView can advance the frame window, acknowledge a rendered
//! grid or renew a viewer lease. The app supplies the push channel and the
//! epoch check; this module owns the attachment and its input order.
use reverie_peer::{
    Frames, HistoryClient, Input, Run, Viewer,
    link::{Operation, frame_header},
    terminal::{MAX_INPUT, valid_grid},
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::{Semaphore, mpsc, oneshot},
};

use uuid::Uuid;

pub type Result<T> = std::result::Result<T, &'static str>;
pub const CLOSED: &str = "offline";
const IN_USE: &str = "in_use";
const INVALID: &str = "invalid";
pub const STOPPED: &str = "unavailable";
const MAX_CANVASES: usize = 8;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub viewer_epoch: u32,
    pub pairing: Uuid,
    pub owner: Uuid,
    pub connection: Uuid,
    pub run: Run,
    pub attachment: Uuid,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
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

pub struct Terminals {
    runtime: Handle,
    entries: Registry,
}

impl Terminals {
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            entries: Registry::default(),
        }
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }

    pub fn remove(&self, pairing: Uuid) {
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

    pub fn submit(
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

    pub async fn history(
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

    /// A live connection with a closed attachment indicates a terminal-only
    /// stop (including local takeover). Retrying requires an explicit gesture.
    pub fn error(target: Target, viewer: Option<Arc<Viewer>>) -> &'static str {
        if viewer
            .and_then(|v| v.session())
            .is_some_and(|s| s.connection() == target.connection && s.connected())
        {
            STOPPED
        } else {
            CLOSED
        }
    }

    /// `viewer` is the target grant's viewer, if the app still has one.
    pub fn open(
        &self,
        target: Target,
        cols: u16,
        rows: u16,
        take_control: bool,
        viewer: Option<Arc<Viewer>>,
        push: impl Fn(Vec<u8>) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        if target.attachment.is_nil() || !valid_grid(cols, rows) {
            return Err(INVALID);
        }
        let viewer = viewer.ok_or(CLOSED)?;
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
        let entries = self.entries.clone();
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
        let opening = session.open_terminal(target.run, cols, rows, take_control);
        self.runtime.spawn(async move {
            let work = async {
                let (input, frames) = opening.await.map_err(|_| CLOSED)?;
                slot.history.set(input.history()).map_err(|_| INVALID)?;
                pump(input, frames, requests, &push).await
            };
            let result = tokio::select! {
                biased;
                _ = cancelled => Err(CLOSED),
                result = work => result,
            };
            {
                let mut entries = entries.lock().unwrap();
                if entries
                    .get(&target.attachment)
                    .is_some_and(|e| Arc::ptr_eq(&e.slot, &slot))
                {
                    entries.remove(&target.attachment);
                }
            }
            // Short local end markers cannot be valid terminal frames.
            let _ = push(if !session.connected() {
                Vec::new()
            } else if result == Err(IN_USE) {
                vec![1]
            } else {
                vec![0]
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
                    let frame = result.map_err(|error| match error {
                        device_link::Error::Refused => IN_USE,
                        _ => CLOSED,
                    })?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn close_before_first_poll_cancels_opening_without_sending_input() {
        let registry = Terminals::new(Handle::current());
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
