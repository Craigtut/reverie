//! Settings commands for notifications.

use reverie_core::WorkspaceService;
use reverie_core::domain::WorkspaceSnapshot;
use reverie_core::notice::NoticePreferences;
use serde::Deserialize;
use tauri::{AppHandle, State};

use super::Notifications;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetNoticePreferencesRequest {
    preferences: NoticePreferences,
}

/// Persist which notices the user wants and apply them to the live router.
#[tauri::command]
pub(crate) fn set_notice_preferences(
    service: State<'_, WorkspaceService>,
    notifications: State<'_, Notifications>,
    request: SetNoticePreferencesRequest,
) -> Result<WorkspaceSnapshot, String> {
    let snapshot = service
        .set_notice_preferences(request.preferences)
        .map_err(|err| err.to_string())?;
    notifications
        .router()
        .set_preferences(snapshot.workspace.notice_preferences.clone());
    Ok(snapshot)
}

/// Send a sample notification. Returns the delivery backend ("native",
/// "script", "toast" or "unsupported") so Settings can explain what to expect.
#[tauri::command]
pub(crate) fn send_test_notice(app: AppHandle) -> String {
    super::send_test(&app).to_owned()
}
