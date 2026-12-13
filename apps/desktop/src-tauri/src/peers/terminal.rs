//! Keep WebView responses binary and release the roster lock before waiting
//! on a remote terminal. Only a locally authorized run can create a lease.
use super::Peers;
use crate::terminal::runtime::RemoteTerminal;
use reverie_core::peer::{Terminal, TerminalError};
use reverie_peer::terminal::{TerminalAction, TerminalRequest};
use tauri::{State, WebviewWindow, ipc::Response};

#[tauri::command]
pub(crate) async fn peer_terminal(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    viewer_epoch: u32,
    request: TerminalRequest,
) -> Result<Response, TerminalError> {
    let pending = peers
        .main(&window)
        .map_err(|_| TerminalError::Invalid)?
        .viewer(viewer_epoch)
        .map_err(|_| TerminalError::Interrupted)?
        .terminal(request)?;
    tauri::async_runtime::spawn_blocking(move || pending.wait())
        .await
        .map_err(|_| TerminalError::Interrupted)?
        .map(Response::new)
}

impl Terminal for RemoteTerminal {
    fn apply(&mut self, action: TerminalAction) -> anyhow::Result<Option<Vec<u8>>> {
        match action {
            TerminalAction::Input { input } => self.input(&input)?,
            TerminalAction::Paste { text } => self.paste(text)?,
            TerminalAction::Resize { cols, rows } => self.resize(cols, rows)?,
            TerminalAction::History {
                start_id,
                count,
                generation,
            } => {
                return self.history(start_id, count, generation).map(Some);
            }
            _ => anyhow::bail!("Unexpected terminal operation"),
        }
        Ok(None)
    }

    fn drain(&mut self) -> anyhow::Result<Vec<Vec<u8>>> {
        RemoteTerminal::drain(self)
    }
}
