//! Menu bar controls stay available with the main window hidden.
use crate::{
    terminal::runtime::{TerminalRuntimeStatus, TerminalSessionRuntime},
    updates::Updates,
};
use reverie_core::{WorkspaceService, activity::ActivityStatus};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Listener, Manager, Wry};

pub const ID: &str = "session-owner";

struct Items {
    activity: MenuItem<Wry>,
    update: MenuItem<Wry>,
    refreshing: AtomicBool,
}

#[derive(Default)]
pub(crate) struct Counts {
    running: usize,
    working: usize,
    attention: usize,
    reconnecting: usize,
    unknown: bool,
}
impl Counts {
    pub fn busy(&self) -> bool {
        self.working + self.attention + self.reconnecting > 0 || self.unknown
    }
    pub fn has_sessions(&self) -> bool {
        self.running + self.reconnecting > 0 || self.unknown
    }
    fn label(&self) -> String {
        if self.reconnecting == 1 {
            return "Reconnecting to 1 session".into();
        }
        if self.reconnecting > 0 {
            return format!("Reconnecting to {} sessions", self.reconnecting);
        }
        if self.unknown {
            return "Checking sessions…".into();
        }
        if self.running == 0 {
            return "No running sessions".into();
        }
        if self.attention == 1 {
            return format!("{} running, 1 needs attention", self.running);
        }
        if self.attention > 1 {
            return format!(
                "{} running, {} need attention",
                self.running, self.attention
            );
        }
        format!("{} running, {} working", self.running, self.working)
    }
}

pub(crate) fn counts(app: &AppHandle) -> Counts {
    let runtime = app.state::<TerminalSessionRuntime>();
    let mut result = Counts {
        reconnecting: runtime.unresolved_count(),
        ..Default::default()
    };
    let Ok(records) = runtime.list_sessions() else {
        return Counts {
            unknown: true,
            ..result
        };
    };
    let Some(snapshot) = app
        .try_state::<WorkspaceService>()
        .and_then(|s| s.snapshot().ok())
    else {
        return Counts {
            unknown: true,
            ..result
        };
    };
    for run in records
        .into_iter()
        .filter(|r| r.status == TerminalRuntimeStatus::Running)
    {
        result.running += 1;
        let activity = snapshot
            .sessions
            .iter()
            .find(|s| Some(s.id) == run.session_id)
            .and_then(|s| s.latest_activity.as_ref());
        match activity.map(|a| a.status) {
            Some(ActivityStatus::Working) => result.working += 1,
            Some(ActivityStatus::AwaitingPermission | ActivityStatus::AwaitingResponse) => {
                result.attention += 1
            }
            _ => {}
        }
    }
    result
}

pub fn refresh(app: &AppHandle) {
    let Some(items) = app.try_state::<Items>() else {
        return;
    };
    if items.refreshing.swap(true, Ordering::Relaxed) {
        return;
    }
    let handle = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        let items = handle.state::<Items>();
        items.refreshing.store(false, Ordering::Relaxed);
        let status = counts(&handle);
        let _ = items.activity.set_text(status.label());
        let _ = items.activity.set_enabled(status.reconnecting > 0);
        let ready = handle.state::<Updates>().ready_version();
        let _ = items.update.set_text(
            ready
                .as_ref()
                .map(|v| format!("Relaunch to update to {v}"))
                .unwrap_or_else(|| "No update staged".into()),
        );
        let _ = items.update.set_enabled(ready.is_some());
    });
}

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let name = app.config().product_name.as_deref().unwrap_or("Reverie");
    let show = MenuItem::with_id(
        app,
        "owner.show",
        format!("Show {name}"),
        true,
        None::<&str>,
    )?;
    let activity = MenuItem::with_id(
        app,
        "owner.activity",
        "Checking sessions…",
        false,
        None::<&str>,
    )?;
    let update = MenuItem::with_id(app, "owner.update", "No update staged", false, None::<&str>)?;
    let quit = MenuItem::with_id(
        app,
        "owner.quit",
        format!("Quit {name}"),
        true,
        None::<&str>,
    )?;
    let menu = Menu::with_items(app, &[&show, &activity, &update, &quit])?;
    let builder = TrayIconBuilder::with_id(ID)
        .tooltip(name)
        .menu(&menu)
        .on_menu_event(|handle, event| match event.id().as_ref() {
            "owner.show" => restore(handle),
            "owner.activity" => {
                let handle = handle.clone();
                thread::spawn(move || {
                    let runtime = handle.state::<TerminalSessionRuntime>();
                    let Some(service) = handle.try_state::<WorkspaceService>() else { return };
                    let details = runtime.recovery_details(&service);
                    if details.is_empty() { return; }
                    let choice = rfd::MessageDialog::new()
                        .set_title("Session recovery")
                        .set_description(format!("{}\n\nReverie retries automatically. Keep the original session files in place.", details.join("\n\n")))
                        .set_buttons(rfd::MessageButtons::OkCancelCustom("Retry now".into(), "Close".into()))
                        .show();
                    if matches!(choice, rfd::MessageDialogResult::Custom(ref label) if label == "Retry now")
                    {
                        runtime.retry_recovery(&handle);
                    }
                });
            }
            "owner.quit" => crate::lifecycle::request_quit(handle),
            "owner.update" => {
                let app = handle.clone();
                thread::spawn(move || {
                    if let Err(error) = crate::updates::relaunch_from_tray(&app) {
                        rfd::MessageDialog::new()
                            .set_title("Reverie update")
                            .set_description(error)
                            .show();
                    }
                });
            }
            _ => {}
        });
    // The 18 pt menu bar uses a 2x export of branding/Reverie Logo Update.svg.
    #[cfg(target_os = "macos")]
    let builder = builder
        .icon(tauri::include_image!("icons/menu-bar.png"))
        .icon_as_template(true);
    #[cfg(not(target_os = "macos"))]
    let builder = match app.default_window_icon() {
        Some(icon) => builder.icon(icon.clone()),
        None => builder,
    };
    builder.build(app)?;
    app.manage(Items {
        activity,
        update,
        refreshing: AtomicBool::new(false),
    });
    for event in [
        "session_status_changed",
        "terminal_failed",
        "session_activity_changed",
    ] {
        let app = app.clone();
        app.clone().listen_any(event, move |_| refresh(&app));
    }
    refresh(app);
    Ok(())
}

pub fn restore(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        #[cfg(target_os = "macos")]
        let _ = app.set_dock_visibility(true);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
