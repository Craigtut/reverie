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
        voice: reverie_speech::NATIVE_SPEECH,
        keep_awake: cfg!(target_os = "macos"),
        power_status: cfg!(target_os = "macos"),
        modifier_tap: cfg!(target_os = "macos"),
        mac_window_controls: cfg!(target_os = "macos"),
    }
}

#[cfg(all(test, any(target_os = "windows", target_os = "macos")))]
#[test]
fn desktop_exposes_dictation_before_model_setup() {
    let dir = tempfile::tempdir().unwrap();
    assert!(device_capabilities().voice);
    let engine = reverie_speech::SpeechEngine::new(dir.path().into(), std::sync::Arc::new(|_| {}));
    assert!(matches!(
        engine.state(),
        reverie_speech::EngineState::NeedsSetup { bytes } if bytes == engine.model_bytes() && bytes > 0
    ));
}
