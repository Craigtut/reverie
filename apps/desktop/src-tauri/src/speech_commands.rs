//! Desktop-only input selection belongs to the workspace preference service.
use reverie_core::{WorkspaceService, WorkspaceSnapshot};
use reverie_speech::SpeechEngine;
use tauri::State;

/// The available microphone input device names, for the device picker.
#[tauri::command]
pub(crate) async fn list_audio_input_devices() -> Vec<String> {
    // CoreAudio can block on a device driver. Keep the window responsive and
    // avoid piling up more probes each time the user reopens Settings.
    tauri::async_runtime::spawn_blocking(|| {
        static PROBE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Ok(_guard) = PROBE.try_lock() else {
            return Vec::new();
        };
        reverie_speech::list_input_devices()
    })
    .await
    .unwrap_or_default()
}

/// Choose the microphone input device for voice capture (`null`/empty = system
/// default): persist it and push it to the live engine for the next capture.
#[tauri::command]
pub(crate) fn set_voice_input_device(
    service: State<'_, WorkspaceService>,
    engine: State<'_, SpeechEngine>,
    device: Option<String>,
) -> Result<WorkspaceSnapshot, String> {
    let snapshot = service
        .set_voice_input_device(device)
        .map_err(|err| err.to_string())?;
    engine.set_input_device(snapshot.workspace.voice_input_device.clone());
    Ok(snapshot)
}
