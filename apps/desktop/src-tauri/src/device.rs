//! Features of the viewing device, independent of workspace preferences.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceCapabilities {
    platform: &'static str,
    voice: bool,
    keep_awake: bool,
    power_status: bool,
    modifier_tap: bool,
    mac_window_controls: bool,
}

#[tauri::command]
pub(crate) fn device_capabilities() -> DeviceCapabilities {
    DeviceCapabilities {
        platform: std::env::consts::OS,
        voice: cfg!(any(target_os = "macos", target_os = "windows")),
        keep_awake: cfg!(target_os = "macos"),
        power_status: cfg!(target_os = "macos"),
        modifier_tap: cfg!(target_os = "macos"),
        mac_window_controls: cfg!(target_os = "macos"),
    }
}
