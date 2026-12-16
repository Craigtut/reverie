//! The desktop's commands for remote terminals: the window's epoch check
//! and its Tauri push channel over the shared terminal registry.
use super::{super::Peers, DesktopLinks};
use device_link::PairingId;
use reverie_link::terminal::{Action, CLOSED, Result, Target, Terminals};
use tauri::{
    Manager, State, WebviewWindow,
    ipc::{Channel, InvokeResponseBody, Response},
};

impl DesktopLinks {
    fn viewer(&self, target: Target) -> Option<std::sync::Arc<reverie_peer::Viewer>> {
        let id = PairingId::from_bytes(*target.pairing.as_bytes());
        self.sessions.as_ref()?.viewer(id)
    }

    fn terminal_error(&self, target: Target) -> &'static str {
        Terminals::error(target, self.viewer(target))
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
    take_control: Option<bool>,
    frames: Channel<InvokeResponseBody>,
) -> Result<()> {
    let state = peers.main(&window).map_err(|_| CLOSED)?;
    check(&state, target)?;
    window
        .try_state::<DesktopLinks>()
        .ok_or(CLOSED)?
        .open_terminal(
            target,
            cols,
            rows,
            take_control.unwrap_or_default(),
            move |bytes| {
                frames
                    .send(InvokeResponseBody::Raw(bytes))
                    .map_err(|_| CLOSED)
            },
        )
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

impl DesktopLinks {
    pub(super) fn open_terminal(
        &self,
        target: Target,
        cols: u16,
        rows: u16,
        take_control: bool,
        push: impl Fn(Vec<u8>) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        self.terminals
            .open(target, cols, rows, take_control, self.viewer(target), push)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reverie_peer::Run;
    use uuid::Uuid;

    #[test]
    fn a_stale_window_epoch_cannot_reach_an_attachment() {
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
        assert!(check(&state, target).is_ok());
        assert!(
            check(
                &state,
                Target {
                    viewer_epoch: 1,
                    ..target
                }
            )
            .is_err()
        );
    }
}
