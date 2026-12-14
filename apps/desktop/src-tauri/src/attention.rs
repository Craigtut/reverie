//! The desktop's handler for agent-raised attention (the `attention` bridge
//! tool), and the user's dismiss command.
//!
//! The bridge authenticates the calling session and hands the call here. A raise
//! is persisted on the session record (so it survives a restart and reaches
//! every surface through the snapshot), the UI is told to refetch, and the
//! notice router may send a system notification.

use reverie_core::WorkspaceService;
use reverie_core::attention::{AttentionCall, AttentionHandler};
use reverie_core::domain::{SessionId, WorkspaceSnapshot};
use reverie_core::time::now_iso8601;
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};

const SESSION_RECORD_CHANGED_EVENT: &str = "session_record_changed";

pub(crate) struct DesktopAttention {
    pub(crate) app: AppHandle,
}

impl AttentionHandler for DesktopAttention {
    fn handle(&self, session: SessionId, call: AttentionCall) -> anyhow::Result<Value> {
        let service = self
            .app
            .try_state::<WorkspaceService>()
            .ok_or_else(|| anyhow::anyhow!("workspace unavailable"))?;
        let result = match call {
            AttentionCall::Raise { message } => {
                let (attention, _) =
                    service.raise_session_attention(session, &message, now_iso8601())?;
                crate::notifications::on_attention(&self.app, &service, session, &attention);
                json!({
                    "raised": true,
                    "message": attention.message,
                    "note": "The user has been asked to look. Their next reply clears this."
                })
            }
            AttentionCall::Withdraw => {
                service.clear_session_attention(session)?;
                crate::notifications::withdraw(&self.app, session);
                json!({ "cleared": true })
            }
        };
        let _ = self.app.emit(SESSION_RECORD_CHANGED_EVENT, ());
        Ok(result)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DismissSessionAttentionRequest {
    shell_session_id: SessionId,
}

/// The user dismissed an agent's attention request without replying.
#[tauri::command]
pub(crate) fn dismiss_session_attention(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    request: DismissSessionAttentionRequest,
) -> Result<WorkspaceSnapshot, String> {
    let snapshot = service
        .clear_session_attention(request.shell_session_id)
        .map_err(|err| err.to_string())?;
    crate::notifications::withdraw(&app, request.shell_session_id);
    Ok(snapshot)
}
