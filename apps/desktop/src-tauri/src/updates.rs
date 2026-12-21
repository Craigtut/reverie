//! One update per running desktop. A WebView only observes its progress.
//! The updater verifies the archive on download and again before installation.
#[cfg(not(windows))]
mod bundle;
mod journal;
mod restart;
#[cfg(all(windows, feature = "update-rehearsal"))]
#[path = "../tests/session_host/windows.rs"]
pub(crate) mod trial;
#[cfg(windows)]
mod windows;
pub(crate) use journal::{commit_exit, expected_runs};

use crate::state::{Shutdown, ShutdownState};
use crate::terminal::{
    host::{self, Owner},
    runtime::{TerminalRuntimeStatus, TerminalSessionRuntime},
};
use anyhow::{Context, Result, ensure};
use restart::{RestartDecision, RestartRequests, StopPrompt};
use reverie_core::session_supervision::ExpectedRuns;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State, ipc::Channel};
use tauri_plugin_updater::{Update, UpdaterExt};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Updates {
    // Only serialize network operations. Quit can always proceed during a download.
    network: tauri::async_runtime::Mutex<()>,
    candidate: Mutex<Option<Update>>,
    ready: Mutex<Option<Arc<Package>>>,
}

struct Package {
    update: Update,
    bytes: Vec<u8>,
    restart: RestartRequests,
}

impl Updates {
    fn staged(&self) -> Option<Arc<Package>> {
        self.ready.lock().unwrap().clone()
    }
    pub fn ready_version(&self) -> Option<String> {
        self.staged().map(|p| p.update.version.clone())
    }
}

// In a bare cargo run the updater would resolve the build output directory
// itself as the replacement target. Only installed bundles can be updated.
fn enabled(app: &AppHandle) -> bool {
    if crate::commands::is_dev_channel(app) {
        return false;
    }
    #[cfg(windows)]
    return cfg!(target_arch = "x86_64")
        && std::env::current_exe().is_ok_and(|path| windows::installed(&path));
    #[cfg(not(windows))]
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::PathBuf::from))
        .is_some_and(|p| {
            cfg!(target_os = "macos")
                && p.ends_with("Contents/MacOS")
                && p.ancestors()
                    .nth(2)
                    .is_some_and(|root| root.extension().is_some_and(|ext| ext == "app"))
        })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdaterStatus {
    version: String,
    enabled: bool,
    ready_version: Option<String>,
}

#[tauri::command]
pub(crate) fn updater_status(app: AppHandle, updates: State<'_, Updates>) -> UpdaterStatus {
    UpdaterStatus {
        version: app.package_info().version.to_string(),
        enabled: enabled(&app),
        ready_version: updates.ready_version(),
    }
}

#[derive(Serialize)]
pub(crate) struct Offer {
    version: String,
    notes: Option<String>,
}
impl From<&Update> for Offer {
    fn from(update: &Update) -> Self {
        Self {
            version: update.version.clone(),
            notes: update.body.clone(),
        }
    }
}

#[tauri::command]
pub(crate) async fn check_update(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> Result<Option<Offer>, String> {
    if !enabled(&app) {
        return Ok(None);
    }
    let _network = updates.network.lock().await;
    if let Some(package) = updates.staged() {
        return Ok(Some(Offer::from(&package.update)));
    }
    let builder = app.updater_builder();
    // The default Windows callback hides the window and drops the tray before
    // ShellExecute can report failure. Keep both usable if setup cannot start.
    #[cfg(windows)]
    let builder = builder.on_before_exit(|| {});
    let update = builder
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;
    let offer = update.as_ref().map(Offer::from);
    *updates.candidate.lock().unwrap() = update;
    Ok(offer)
}

#[tauri::command]
pub(crate) async fn download_update(
    app: AppHandle,
    updates: State<'_, Updates>,
    on_progress: Channel<f64>,
) -> Result<(), String> {
    let _network = updates.network.lock().await;
    if updates.staged().is_some() {
        return Ok(());
    }
    let update = updates
        .candidate
        .lock()
        .unwrap()
        .clone()
        .ok_or("Check for an update first.")?;
    let mut downloaded = 0u64;
    let mut sent = 0;
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                if let Some(size) = total.filter(|s| *s > 0) {
                    let percent = (downloaded.saturating_mul(100) / size).min(99);
                    if percent > sent {
                        let _ = on_progress.send(percent as f64 / 100.);
                        sent = percent;
                    }
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(not(windows))]
    let identifier = app.config().identifier.clone();
    let package = tauri::async_runtime::spawn_blocking(move || -> Result<Package> {
        #[cfg(windows)]
        let protocol = Some(windows::inspect(&update, &bytes)?);
        #[cfg(not(windows))]
        let protocol = bundle::inspect(&bytes, &identifier, &update.version)?;
        Ok(Package {
            update,
            bytes,
            restart: RestartRequests::new(protocol),
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    *updates.ready.lock().unwrap() = Some(Arc::new(package));
    let _ = on_progress.send(1.);
    crate::tray::refresh(&app);
    Ok(())
}

fn apply(app: &AppHandle, package: &Package, relaunch: bool) -> Result<()> {
    let owner = app.state::<Owner>();
    let runtime = app.state::<TerminalSessionRuntime>();
    let preserve = relaunch && package.restart.can_preserve;
    if preserve {
        runtime.verify_managed(&owner)?;
    } else {
        owner.verify_stopped()?;
    }
    journal::prepare(
        &owner.root,
        app.package_info().version.to_string(),
        package.update.version.clone(),
        || {
            if !preserve {
                return Ok(ExpectedRuns::new());
            }
            let tickets = host::inventory(&owner.root)?;
            for session in runtime.list_sessions()? {
                if session.status == TerminalRuntimeStatus::Running {
                    ensure!(
                        tickets
                            .iter()
                            .any(|t| t.run.terminal_id == session.terminal_id
                                && t.run.session_id == session.session_id),
                        "A running session lost its recovery record. Wait for it to reconnect before updating."
                    );
                }
            }
            Ok(live_runs(tickets, &owner.root))
        },
    )?;
    #[cfg(windows)]
    let result = (|| {
        windows::check_helpers(&owner.root, &std::env::current_exe()?)?;
        // Tauri exits directly after starting NSIS. RunEvent::Exit won't run.
        crate::shutdown_marker::note_clean_shutdown(app);
        windows::install(&package.update, &package.bytes, relaunch)
    })();
    #[cfg(not(windows))]
    let result = package.update.install(&package.bytes);
    if let Err(error) = result {
        #[cfg(windows)]
        crate::shutdown_marker::detect_unclean_shutdown_and_arm(app);
        // The installer already reports its failure to the caller. Keep
        // protecting runs if we cannot prove that they are still accounted for.
        if let Err(e) = reconcile_runs(&owner, &runtime, None) {
            eprintln!("[reverie] recovery after failed installation: {e:#}");
        }
        return Err(error).context("Reverie couldn't install the update.");
    }
    Ok(())
}

fn reconcile_runs(
    owner: &Owner,
    runtime: &TerminalSessionRuntime,
    version: Option<&str>,
) -> Result<Option<String>> {
    let inventory = host::inventory(&owner.root)?;
    let tickets = inventory
        .iter()
        .map(|t| (t.run.terminal_id, t.run.session_id))
        .collect();
    let recovered = if runtime.verify_managed(owner).is_ok() {
        let mut live: ExpectedRuns = runtime
            .list_sessions()?
            .into_iter()
            .filter(|s| s.status == TerminalRuntimeStatus::Running)
            .map(|s| (s.terminal_id, s.session_id))
            .collect();
        // The monitor might not have committed the receipt yet.
        for ticket in inventory {
            if ticket.settled(&owner.root) {
                live.remove(&ticket.run.terminal_id);
            }
        }
        Some(live)
    } else {
        None
    };
    journal::reconcile(&owner.root, version, &tickets, recovered.as_ref())
}

// Never treat a recorded update as consent to stop a terminal or rerun the
// installer. Repeated audit passes only report a discrepancy once.
pub(crate) fn reconcile_install(app: &AppHandle) {
    let owner = app.state::<Owner>();
    if !owner.root.join("update.intent").exists() {
        return;
    }
    let runtime = app.state::<TerminalSessionRuntime>();
    let result = {
        let _guard = runtime.lifecycle.lock().unwrap();
        if app.state::<ShutdownState>().get() != Shutdown::Open {
            return;
        }
        reconcile_runs(
            &owner,
            &runtime,
            Some(&app.package_info().version.to_string()),
        )
    };
    match result {
        Ok(Some(message)) => {
            std::thread::spawn(move || {
                rfd::MessageDialog::new()
                    .set_title("Reverie update recovery")
                    .set_description(message)
                    .set_level(rfd::MessageLevel::Warning)
                    .show();
            });
        }
        Ok(None) => {}
        Err(error) => eprintln!("[reverie] update recovery pending: {error:#}"),
    }
}

pub(crate) fn install_on_quit(app: &AppHandle) {
    if let Some(package) = app.state::<Updates>().staged() {
        if let Err(error) = apply(app, &package, false) {
            eprintln!("[reverie] install on quit failed: {error:#}");
        }
    }
}

fn live_runs(tickets: Vec<host::Ticket>, root: &std::path::Path) -> ExpectedRuns {
    tickets
        .into_iter()
        .filter(|t| !t.settled(root))
        .map(|t| (t.run.terminal_id, t.run.session_id))
        .collect()
}

// A prompt leaves the app open and holds no lock. Confirming starts a fresh
// check under the launch barrier, including sessions opened during the prompt.
fn relaunch(app: &AppHandle, request_id: Option<Uuid>) -> Result<Option<StopPrompt>, String> {
    let runtime = app.state::<TerminalSessionRuntime>();
    let shutdown = app.state::<ShutdownState>();
    let owner = app.state::<Owner>();
    let package = app
        .state::<Updates>()
        .staged()
        .ok_or("Download an update first.")?;
    let stop = {
        let _guard = runtime.lifecycle.lock().unwrap();
        if shutdown.get() != Shutdown::Open || owner.quitting() {
            return Err("Reverie is already quitting or updating.".into());
        }
        let decision = package
            .restart
            .decide(request_id, || {
                journal::ensure_available(&owner.root)?;
                runtime.verify_managed(&owner)?;
                Ok(live_runs(host::inventory(&owner.root)?, &owner.root))
            })
            .map_err(|e| format!("{e:#}"))?;
        match decision {
            RestartDecision::Ask(prompt) => return Ok(Some(prompt)),
            RestartDecision::Stop => {
                shutdown.set(Shutdown::Stopping);
                true
            }
            RestartDecision::Proceed => {
                shutdown.set(Shutdown::Installing);
                false
            }
        }
    };
    let install = || {
        if stop {
            crate::lifecycle::stop_agents(&runtime, &owner)?;
            shutdown.set(Shutdown::Installing);
        }
        apply(app, &package, true)
    };
    if let Err(e) = install() {
        shutdown.set(Shutdown::Open);
        return Err(format!("{e:#}"));
    }
    // Only the Mac updater returns on success. NSIS owns the Windows restart.
    shutdown.set(Shutdown::Relaunch);
    #[cfg(not(windows))]
    app.request_restart();
    Ok(None)
}

pub(crate) fn relaunch_from_tray(app: &AppHandle) -> Result<(), String> {
    let mut request_id = None;
    while let Some(prompt) = relaunch(app, request_id)? {
        if !prompt.confirm_native() {
            break;
        }
        request_id = Some(prompt.request_id);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn install_update_and_relaunch(
    app: AppHandle,
    request_id: Option<Uuid>,
) -> Result<Option<StopPrompt>, String> {
    tauri::async_runtime::spawn_blocking(move || relaunch(&app, request_id))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    fn advertised_contract_matches_host() {
        let contract = format!(
            "!define REVERIE_HOST_PROTOCOL {}",
            crate::terminal::host::VERSION
        );
        assert!(
            include_str!("../native/installer.nsh")
                .lines()
                .any(|line| line == contract)
        );
        let info = plist::Value::from_reader(std::io::Cursor::new(include_bytes!("../Info.plist")))
            .unwrap();
        assert_eq!(
            info.as_dictionary().unwrap()["ReverieSessionHostProtocol"].as_unsigned_integer(),
            Some(crate::terminal::host::VERSION as u64)
        );
    }
}
