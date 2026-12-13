//! Route explicit Quit through a single owner. A missing or wedged WebView
//! cannot prevent a native quit, or confirm an earlier attempt after recovery.
use crate::state::{Shutdown, ShutdownState};
use crate::terminal::{host::Owner, runtime::TerminalSessionRuntime};
use crate::{tray, updates};
use std::{sync::Mutex, thread, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct Attempt {
    id: u64,
    response: Option<Response>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Response {
    Waiting,
    Web,
    Native,
}

#[derive(Default)]
pub(crate) struct QuitRequests(Mutex<Attempt>);

impl QuitRequests {
    fn transition(&self, id: u64, from: Response, to: Option<Response>) -> bool {
        let mut attempt = self.0.lock().unwrap();
        if attempt.id != id || attempt.response != Some(from) {
            return false;
        }
        attempt.response = to;
        true
    }
}

pub(crate) fn request_quit(app: &AppHandle) {
    if app.state::<ShutdownState>().get() != Shutdown::Open {
        return;
    }
    let requests = app.state::<QuitRequests>();
    let id = {
        let mut attempt = requests.0.lock().unwrap();
        if matches!(attempt.response, Some(Response::Waiting | Response::Native)) {
            return;
        }
        attempt.id += 1;
        attempt.response = Some(Response::Waiting);
        attempt.id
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
        thread::sleep(Duration::from_millis(1500));
        let requests = app.state::<QuitRequests>();
        if !requests.transition(id, Response::Waiting, Some(Response::Native)) {
            return;
        }
        if tray::counts(&app).has_sessions() {
            let choice = rfd::MessageDialog::new()
                .set_title("Quit Reverie?")
                .set_description("Quitting stops all local agents, including any unfinished work.")
                .set_level(rfd::MessageLevel::Warning)
                .set_buttons(rfd::MessageButtons::OkCancelCustom(
                    "Quit and stop agents".into(),
                    "Keep Reverie open".into(),
                ))
                .show();
            if !matches!(choice,rfd::MessageDialogResult::Custom(ref label) if label=="Quit and stop agents")
            {
                requests.transition(id, Response::Native, None);
                return;
            }
        }
        if requests.transition(id, Response::Native, None) {
            if let Err(message) = quit(&app) {
                rfd::MessageDialog::new()
                    .set_title("Reverie couldn't quit")
                    .set_description(message)
                    .set_level(rfd::MessageLevel::Error)
                    .show();
            }
        }
    });
}

#[tauri::command]
pub(crate) fn acknowledge_quit(requests: State<'_, QuitRequests>, request_id: u64) -> bool {
    requests.transition(request_id, Response::Waiting, Some(Response::Web))
}

#[tauri::command]
pub(crate) async fn confirm_quit(app: AppHandle, request_id: u64) -> Result<(), String> {
    if !app
        .state::<QuitRequests>()
        .transition(request_id, Response::Web, None)
    {
        return Err("This quit request has expired.".into());
    }
    tauri::async_runtime::spawn_blocking(move || quit(&app))
        .await
        .map_err(|e| e.to_string())?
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
        owner.begin_quit().map_err(|e| e.to_string())?;
        shutdown.set(Shutdown::Stopping);
    }
    // An interrupted or incomplete stop keeps the marker. Reconciliation
    // continues on the next audit and before new sessions can launch.
    if let Err(error) = runtime
        .shutdown_all()
        .and_then(|_| owner.verify_stopped())
        .and_then(|_| owner.finish_quit())
    {
        shutdown.set(Shutdown::Open);
        return Err(error.to_string());
    }
    updates::install_on_quit(app);
    shutdown.set(Shutdown::Quit);
    app.exit(0);
    Ok(())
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
