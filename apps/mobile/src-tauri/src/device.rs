//! What this device can do, reported to the shared web app so it renders the
//! viewer role. Mirrors the desktop `device_capabilities` command's shape.

use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCapabilities {
    platform: &'static str,
    role: &'static str,
    touch: bool,
    voice: bool,
    keep_awake: bool,
    power_status: bool,
    modifier_tap: bool,
    mac_window_controls: bool,
}

fn platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "unknown"
    }
}

#[tauri::command]
pub fn device_capabilities() -> DeviceCapabilities {
    DeviceCapabilities {
        platform: platform(),
        role: "viewer",
        touch: cfg!(mobile),
        voice: reverie_speech::NATIVE_SPEECH,
        keep_awake: false,
        power_status: false,
        modifier_tap: false,
        mac_window_controls: false,
    }
}
