//! Remote terminals on a phone: the same frame window, acknowledgements and
//! history as the desktop's viewer, behind this window's epoch.
use super::{PhoneLinks, Viewers};
use device_link::PairingId;
use reverie_link::terminal::{Action, CLOSED, Result, Target, Terminals};
use std::sync::Arc;
use tauri::{
    Manager, State, WebviewWindow,
    ipc::{Channel, InvokeResponseBody, Response},
};

impl PhoneLinks {
    fn viewer(&self, target: Target) -> Option<Arc<reverie_peer::Viewer>> {
        self.sessions
            .viewer(PairingId::from_bytes(*target.pairing.as_bytes()))
    }
}

fn check(viewers: &Viewers, window: &WebviewWindow, target: Target) -> Result<()> {
    match viewers.check(window) {
        Ok(epoch) if *epoch == target.viewer_epoch => Ok(()),
        _ => Err(CLOSED),
    }
}

#[tauri::command]
pub(crate) fn device_link_terminal_open(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
    target: Target,
    cols: u16,
    rows: u16,
    take_control: Option<bool>,
    frames: Channel<InvokeResponseBody>,
) -> Result<()> {
    let epoch = viewers.check(&window).map_err(|_| CLOSED)?;
    if *epoch != target.viewer_epoch {
        return Err(CLOSED);
    }
    let links = window.try_state::<PhoneLinks>().ok_or(CLOSED)?;
    links.running().map_err(|_| CLOSED)?;
    // Hold the epoch so a suspension cannot clear the registry between the
    // check and the registration.
    links.terminals.open(
        target,
        cols,
        rows,
        take_control.unwrap_or_default(),
        links.viewer(target),
        move |bytes| {
            frames
                .send(InvokeResponseBody::Raw(bytes))
                .map_err(|_| CLOSED)
        },
    )
}

#[tauri::command]
pub(crate) async fn device_link_terminal_action(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
    target: Target,
    sequence: u32,
    action: Action,
) -> Result<()> {
    let links = window.try_state::<PhoneLinks>().ok_or(CLOSED)?;
    links.running().map_err(|_| CLOSED)?;
    let error = || Terminals::error(target, links.viewer(target));
    let done = {
        let epoch = viewers.check(&window).map_err(|_| CLOSED)?;
        if *epoch != target.viewer_epoch {
            return Err(CLOSED);
        }
        links
            .terminals
            .submit(target, sequence, action)
            .map_err(|e| if e == CLOSED { error() } else { e })?
    };
    done.await.map_err(|_| error())
}

#[tauri::command]
pub(crate) async fn device_link_terminal_history(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
    target: Target,
    generation: u32,
    start: u64,
    count: u32,
) -> Result<Response> {
    check(&viewers, &window, target)?;
    let links = window.try_state::<PhoneLinks>().ok_or(CLOSED)?;
    links.running().map_err(|_| CLOSED)?;
    links
        .terminals
        .history(target, generation, start, count)
        .await
        .map(Response::new)
}
