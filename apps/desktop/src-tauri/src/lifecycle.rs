//! Route explicit Quit through a single owner. A missing or wedged WebView
//! cannot prevent a native quit, or confirm an earlier attempt after recovery.
use crate::state::{Shutdown, ShutdownState};
use crate::terminal::{host::Owner, runtime::TerminalSessionRuntime};
use crate::{tray, updates};
use std::thread;
use tauri::{AppHandle, Emitter, Manager, State};

mod quit_requests;
pub(crate) use quit_requests::QuitRequests;

pub(crate) fn request_quit(app: &AppHandle) {
    if app.state::<ShutdownState>().get() != Shutdown::Open {
        return;
    }
    let fallback = app.clone();
    let Some(id) = app.state::<QuitRequests>().begin_with_timeout(move |id| {
        let requests = fallback.state::<QuitRequests>();
        if requests.fallback(
            id,
            || tray::counts(&fallback).has_sessions(),
            confirm_native,
        ) {
            if let Err(message) = quit(&fallback) {
                requests.failed(id);
                rfd::MessageDialog::new()
                    .set_title("Reverie couldn't quit")
                    .set_description(message)
                    .set_level(rfd::MessageLevel::Error)
                    .show();
            }
        }
    }) else {
        return;
    };
    tray::restore(app);
    let app = app.clone();
    thread::spawn(move || {
        let busy = tray::counts(&app).busy();
        let _ = app.emit_to(
            "main",
            "app_quit_requested",
            serde_json::json!({"requestId":id,"busy":busy}),
        );
    });
}

fn confirm_native() -> bool {
    const QUIT: &str = "Stop agents and quit";
    let choice = rfd::MessageDialog::new()
        .set_title("Quit Reverie?")
        .set_description("Quitting stops all local agents, including any unfinished work.")
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            QUIT.into(),
            "Cancel".into(),
        ))
        .show();
    matches!(choice, rfd::MessageDialogResult::Custom(label) if label == QUIT)
}

#[tauri::command]
pub(crate) fn acknowledge_quit(requests: State<'_, QuitRequests>, request_id: u64) -> bool {
    requests.acknowledge(request_id)
}

#[tauri::command]
pub(crate) async fn confirm_quit(app: AppHandle, request_id: u64) -> Result<(), String> {
    if !app.state::<QuitRequests>().confirm_web(request_id) {
        return Err("This quit request has expired.".into());
    }
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || quit(&handle))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    if result.is_err() {
        app.state::<QuitRequests>().failed(request_id);
    }
    result
}

fn quit(app: &AppHandle) -> Result<(), String> {
    let runtime = app.state::<TerminalSessionRuntime>();
    let shutdown = app.state::<ShutdownState>();
    let owner = app
        .try_state::<Owner>()
        .ok_or("Reverie is still starting.")?;
    {
        let _guard = runtime.lifecycle.lock().unwrap();
        if shutdown.get() != Shutdown::Open {
            return Err("Reverie is already quitting or updating.".into());
        }
        shutdown.set(Shutdown::Stopping);
    }
    if let Err(error) = stop_agents(&runtime, &owner) {
        shutdown.set(Shutdown::Open);
        return Err(error.to_string());
    }
    updates::install_on_quit(app);
    shutdown.set(Shutdown::Quit);
    app.exit(0);
    Ok(())
}

/// The caller has frozen launches under the lifecycle lock. Leave the quit
/// marker in place if interrupted so recovery can finish the approved stop.
pub(crate) fn stop_agents(runtime: &TerminalSessionRuntime, owner: &Owner) -> anyhow::Result<()> {
    owner.begin_quit()?;
    runtime.shutdown_all()?;
    owner.verify_stopped()?;
    owner.finish_quit()
}

#[cfg(target_os = "macos")]
pub(crate) fn install_quit_handler(app: &AppHandle) -> anyhow::Result<()> {
    static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();
    unsafe extern "C" {
        fn reverie_install_quit_handler(callback: extern "C" fn() -> bool) -> bool;
    }
    extern "C" fn should_quit() -> bool {
        let Some(app) = APP.get() else { return false };
        if app.state::<ShutdownState>().allows_exit() {
            return true;
        }
        request_quit(app);
        false
    }
    let _ = APP.set(app.clone());
    // SAFETY: AppKit setup runs on the main thread. The callback and owned
    // handle remain valid throughout the process, including final termination.
    anyhow::ensure!(
        unsafe { reverie_install_quit_handler(should_quit) },
        "Unable to install the macOS quit handler."
    );
    Ok(())
}
