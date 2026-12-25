//! Tauri adapter shared by the desktop and viewer. Audio never enters the webview.
use reverie_speech::{CaptureId, EngineState, MicPermission, TranscriptResult};
use reverie_speech::{CaptureSignal, SignalSink, SpeechEngine};
use std::sync::Arc;
use std::time::Instant;
use tauri::State;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager};

/// Current engine state, for the frontend's initial paint. Subsequent changes
/// arrive via the `speech_engine_state` event.
#[tauri::command]
pub(crate) fn speech_engine_status(engine: State<'_, SpeechEngine>) -> EngineState {
    engine.state()
}

/// Re-kick provisioning (e.g. a retry after an error). Idempotent.
#[tauri::command]
pub(crate) fn speech_provision(engine: State<'_, SpeechEngine>) -> EngineState {
    engine.provision();
    engine.state()
}

/// Current microphone authorization, for the permission affordance.
#[tauri::command]
pub(crate) fn speech_mic_permission_status(engine: State<'_, SpeechEngine>) -> MicPermission {
    engine.mic_permission()
}

// Ask outside the capture queue. The permission UI itself may enqueue a
// suspension, which must finish before the new recording starts.
#[cfg(mobile)]
#[tauri::command]
pub(crate) async fn speech_authorize_microphone(
    window: tauri::WebviewWindow,
) -> Result<(), String> {
    let app = window.app_handle().clone();
    let start = Instant::now();
    #[cfg(target_os = "android")]
    let result = crate::microphone::authorize(window).await;
    #[cfg(target_os = "ios")]
    let result = tauri::async_runtime::spawn_blocking(reverie_speech::authorize_microphone)
        .await
        .map_err(|e| e.to_string())?;
    timing(&app, "permission", start, result.is_ok());
    result
}

#[tauri::command]
pub(crate) async fn speech_start_capture(
    app: AppHandle,
    engine: State<'_, SpeechEngine>,
    on_signal: Channel<CaptureSignal>,
    preview: Option<bool>,
) -> Result<CaptureId, String> {
    let start = Instant::now();
    let sink: SignalSink = Arc::new(move |sig| {
        let _ = on_signal.send(sig);
    });
    let handle = engine.handle();
    let result = tauri::async_runtime::spawn_blocking(move || {
        handle.start_capture(sink, preview.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?;
    timing(&app, "mic_open", start, result.is_ok());
    result
}

/// Finish a capture and transcribe. Async + `spawn_blocking` because it waits on
/// the engine worker's reply (the same pattern as `read_terminal_rows`).
/// Returns the final transcript; the caller routes it.
#[tauri::command]
pub(crate) async fn speech_stop_capture(
    app: AppHandle,
    engine: State<'_, SpeechEngine>,
    capture_id: CaptureId,
) -> Result<TranscriptResult, String> {
    let handle = engine.handle();
    let start = Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || handle.stop_capture(capture_id))
        .await
        .map_err(|err| err.to_string())?;
    timing(&app, "preview", start, result.is_ok());
    result
}

/// Abort a capture: drop the audio, return no transcript. Fast (just signals the
/// worker).
#[tauri::command]
pub(crate) fn speech_cancel_capture(engine: State<'_, SpeechEngine>, capture_id: CaptureId) {
    engine.handle().cancel_capture(capture_id);
}

pub(crate) fn create(app: &AppHandle) -> tauri::Result<SpeechEngine> {
    let dir = app
        .path()
        .app_cache_dir()?
        .join("speech/cohere-2-nano-q8-v1");
    let app = app.clone();
    let warming = std::sync::Mutex::new(None);
    Ok(SpeechEngine::new(
        dir,
        Arc::new(move |state| {
            match &state {
                EngineState::Provisioning {
                    phase: reverie_speech::ProvisionPhase::Optimizing,
                    ..
                } => {
                    *warming.lock().unwrap() = Some(Instant::now());
                }
                EngineState::Ready | EngineState::Error { .. } => {
                    if let Some(start) = warming.lock().unwrap().take() {
                        timing(
                            &app,
                            "model_prepare",
                            start,
                            matches!(state, EngineState::Ready),
                        );
                    }
                }
                _ => (),
            }
            let _ = app.emit("speech_engine_state", &state);
            // Wi-Fi may have returned while an earlier read was cancelling.
            if matches!(state, EngineState::NeedsSetup { .. }) {
                crate::voice_setup::refresh(&app);
            }
        }),
    ))
}

// Content-free diagnostics for dev builds. No session IDs, audio or transcripts.
fn timing(app: &AppHandle, stage: &'static str, start: Instant, success: bool) {
    if !cfg!(debug_assertions) || !app.config().identifier.ends_with(".dev") {
        return;
    }
    let elapsed = start.elapsed().as_millis();
    let Ok(cache) = app.path().app_cache_dir() else {
        return;
    };
    let path = cache.join("speech-timings.log");
    let _ = std::fs::create_dir_all(cache);
    let rotate = path.metadata().is_ok_and(|meta| meta.len() > 32 * 1024);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .append(!rotate)
        .truncate(rotate)
        .open(path)
    {
        use std::io::Write;
        let _ = writeln!(file, "{stage} {elapsed}ms success={success}");
    }
}
