//! Reverie's phone and tablet app. It is a viewer: it browses paired
//! computers and controls their sessions, and never runs agents itself.

mod device;
mod links;
mod vault;

use tauri::{Manager, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Reads a computer's invitation QR code when pairing.
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .manage(links::Viewers::default())
        .setup(|app| {
            links::observe_network(app.handle());
            links::restore(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Leaving the foreground freezes the page: release what it holds.
            WindowEvent::Suspended => links::suspend(window.app_handle()),
            WindowEvent::Resumed => links::wake(window.app_handle()),
            _ => (),
        })
        .invoke_handler(tauri::generate_handler![
            device::device_capabilities,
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
