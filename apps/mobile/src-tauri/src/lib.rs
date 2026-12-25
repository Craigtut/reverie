//! Reverie's phone and tablet app. It is a viewer: it browses paired
//! computers and controls their sessions, and never runs agents itself.

mod device;
mod links;
#[cfg(target_os = "android")]
mod microphone;
#[path = "../../../shared/network.rs"]
mod network;
#[path = "../../../shared/speech.rs"]
mod speech;
mod vault;
#[path = "../../../shared/voice_setup.rs"]
mod voice_setup;

use tauri::{Manager, WindowEvent};
use tauri_plugin_opener::OpenerExt;

// Terminal content comes from another machine. Only open web destinations
// on this viewer. Never interpret a remote file path or a custom URL scheme.
#[tauri::command]
async fn open_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let url = tauri::Url::parse(&url).map_err(|_| "Invalid web address")?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err("Expected a web address".into());
    }
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|error| error.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Reads a computer's invitation QR code when pairing.
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .plugin(tauri_plugin_opener::init())
        .manage(links::Viewers::default())
        .setup(|app| {
            app.manage(speech::create(app.handle())?);
            voice_setup::init(app.handle(), true)?;
            links::restore(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Leaving the foreground freezes the page: release what it holds.
            WindowEvent::Suspended => {
                window.state::<reverie_speech::SpeechEngine>().suspend();
                links::suspend(window.app_handle());
            }
            WindowEvent::Resumed => {
                links::wake(window.app_handle());
                voice_setup::refresh(window.app_handle());
            }
            _ => (),
        })
        .invoke_handler(tauri::generate_handler![
            voice_setup::speech_download_settings,
            voice_setup::speech_set_auto_download,
            speech::speech_authorize_microphone,
            speech::speech_engine_status,
            speech::speech_provision,
            speech::speech_mic_permission_status,
            speech::speech_start_capture,
            speech::speech_stop_capture,
            speech::speech_cancel_capture,
            device::device_capabilities,
            open_url,
            links::device_link_action,
            links::peer_state,
            links::peer_command,
            links::peer_retry,
            links::peer_reload,
            links::peer_reset_pairings,
            links::terminal::device_link_terminal_open,
            links::terminal::device_link_terminal_action,
            links::terminal::device_link_terminal_history,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Reverie");
}
