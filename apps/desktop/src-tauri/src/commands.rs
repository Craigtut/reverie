//! Tauri command surface: every `#[tauri::command]` the React shell invokes,
//! the request/response DTOs they deserialize, and the helpers scoped to them.
//! Handlers are thin wrappers over `WorkspaceService` and the terminal runtime.

use std::collections::HashSet;
use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use reverie_core::agents::{
    AgentAdapter, ClaudeCodeAdapter, ClaudeTranscriptMigration, built_in_adapters,
    ensure_claude_transcript_under_cwd,
};
use reverie_core::approval::ApprovalDecision;
use reverie_core::domain::{AgentKind, FocusId, LaunchPolicy, ProjectId, SessionId, ThemeMode};
use reverie_core::hook_config::{hook_url, write_claude_settings};
use reverie_core::hook_server::{HookServerControl, HookSource};
use reverie_core::terminal::{TerminalFrame, TerminalId};
use reverie_core::{
    AdapterDetection, ConnectionService, RegisteredSession, SessionAddress, TerminalSpawnSpec,
    WorkspaceService, WorkspaceSnapshot,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

#[cfg(unix)]
use crate::bridge::{BridgeInfo, mint_session_secret};
use crate::state::{HookServerInfo, HookTokenRegistry, ShutdownState, WorkspaceBoot};
use crate::terminal::ghostty::{GhosttyTerminalState, TerminalResizeAnchor};
use crate::terminal::runtime::{
    TerminalSessionRecord, TerminalSessionRuntime, TerminalStreamRequest,
};
use crate::webview_health::WebviewHealth;

const PROOF_COLS: u16 = 120;
const PROOF_ROWS: u16 = 36;
const PROOF_FRAMES: usize = 180;

#[derive(Debug, Serialize)]
pub(crate) struct GhosttyFrameSequence {
    label: &'static str,
    cols: u16,
    rows: u16,
    output_bytes: usize,
    frames: Vec<TerminalFrame>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartSessionRequest {
    session_id: Option<SessionId>,
    terminal_id: Option<TerminalId>,
    spawn_spec: Option<TerminalSpawnSpec>,
    cols: Option<u16>,
    rows: Option<u16>,
    /// Optional initial prompt to deliver to the freshly launched agent (used by
    /// dispatch). Passed to the CLI as a positional arg where supported, else
    /// typed into the PTY after start. Ignored on the dev spawn-spec path.
    initial_prompt: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentCliDetection {
    kind: AgentKind,
    display_name: &'static str,
    executable: Option<String>,
    candidates: Vec<String>,
    /// Detected on this machine (installed and on PATH / at a known location).
    available: bool,
    /// User has this CLI switched on. Enabled by default; only an explicit
    /// toggle-off in settings sets this false. A CLI must be both `available`
    /// and `enabled` to be offered as a session agent.
    enabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectFolderSelection {
    name: String,
    path: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateProjectRequest {
    name: String,
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateFocusRequest {
    project_id: Option<ProjectId>,
    title: String,
    description: Option<String>,
    default_launch_policy: Option<LaunchPolicy>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateSessionRequest {
    focus_id: FocusId,
    title: String,
    agent_kind: AgentKind,
    launch_policy_override: Option<LaunchPolicy>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSessionArchivedRequest {
    shell_session_id: SessionId,
    archived: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CaptureCortexSessionRequest {
    shell_session_id: SessionId,
    cortex_session_id: String,
    metadata_path: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSessionLaunchPolicyRequest {
    session_id: SessionId,
    launch_policy_override: Option<LaunchPolicy>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarkSessionViewedRequest {
    shell_session_id: SessionId,
    /// Frontend-clock ISO 8601 timestamp of the view, stored verbatim so the
    /// persisted seen-marker matches the value the renderer already applied.
    viewed_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSessionFlaggedAtRequest {
    shell_session_id: SessionId,
    /// Frontend-clock ISO 8601 timestamp when the user marked the session for
    /// follow-up, or `None` to clear the flag. Stored verbatim.
    flagged_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSessionSetAsideAtRequest {
    shell_session_id: SessionId,
    /// Frontend-clock ISO 8601 timestamp when the user marked the session "done
    /// for now", or `None` to undo it. Stored verbatim.
    set_aside_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DismissSessionReentryRequest {
    shell_session_id: SessionId,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResolvePermissionRequest {
    shell_session_id: SessionId,
    /// The permission id the card was shown for (`awaitingPermission.id`, shaped
    /// `perm-<sequence>`), so the decision routes to the exact blocked hook.
    request_id: String,
    /// "allow" or "deny".
    decision: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetWorkspaceDefaultLaunchPolicyRequest {
    default_launch_policy: LaunchPolicy,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetWorkspaceThemeRequest {
    theme: ThemeMode,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetWorkspaceKeepAwakeRequest {
    keep_awake_enabled: bool,
    keep_display_awake: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetWorkspaceDefaultAgentKindRequest {
    default_agent_kind: AgentKind,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetTerminalFontSizeRequest {
    terminal_font_size: u16,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetCrtEnabledRequest {
    crt_enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetAgentFullscreenEnabledRequest {
    kind: AgentKind,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetDispatchSettingsRequest {
    dispatch_shortcut: String,
    dispatch_default_voice: bool,
    dispatch_window_x: Option<i32>,
    dispatch_window_y: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClassifyDispatchRequest {
    transcript: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSidebarWidthRequest {
    sidebar_width: u16,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RenameSessionRequest {
    session_id: SessionId,
    /// The new display name. Empty/whitespace clears the custom name so the
    /// session falls back to its automatic OSC-derived title.
    title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RenameFocusRequest {
    focus_id: FocusId,
    title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RenameProjectRequest {
    project_id: ProjectId,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetWorkspaceNavStateRequest {
    /// Opaque, frontend-owned JSON describing the last view (selection, surface,
    /// sidebar accordion). `None` clears it. The backend stores it verbatim.
    nav_state: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetAgentCliEnabledRequest {
    kind: AgentKind,
    enabled: bool,
}

#[tauri::command]
pub(crate) fn app_status() -> &'static str {
    "reverie-desktop-product-shell"
}

/// What the frontend needs to drive the auto-updater: the running app version
/// (shown in Settings and compared against the release manifest) and whether
/// updates are enabled for this build. Updates run on the production channel
/// only; the dev channel is a bare `cargo run` binary with no installable
/// bundle, so it never checks.
#[derive(serde::Serialize)]
pub(crate) struct UpdaterStatus {
    version: String,
    enabled: bool,
}

#[tauri::command]
pub(crate) fn updater_status(app: AppHandle) -> UpdaterStatus {
    UpdaterStatus {
        version: app.package_info().version.to_string(),
        enabled: !is_dev_channel(&app),
    }
}

/// Sentinel returned while the backend is still opening + seeding the database.
/// The frontend treats this as a transient, retryable condition (it re-invokes
/// with backoff) rather than a real load failure, so a cold-start race never
/// leaves the user on a phantom-empty workspace.
pub(crate) const WORKSPACE_STARTING_UP: &str = "reverie:workspace-starting-up";

#[tauri::command]
pub(crate) fn workspace_shell(boot: State<'_, WorkspaceBoot>) -> Result<WorkspaceSnapshot, String> {
    // `boot` is managed from the very start, so this never hits Tauri's hard
    // "state not managed" error; until `setup` has finished seeding, it simply
    // has no service yet and we report a retryable starting-up signal.
    match boot.get() {
        Some(service) => service.snapshot().map_err(|err| err.to_string()),
        None => Err(WORKSPACE_STARTING_UP.to_owned()),
    }
}

#[tauri::command]
pub(crate) fn list_agent_clis(service: State<'_, WorkspaceService>) -> Vec<AgentCliDetection> {
    // A failed read defaults to "nothing disabled" so detection still works if
    // the workspace row is somehow unreadable; the toggle just appears on.
    let disabled = service.disabled_agent_kinds().unwrap_or_default();
    detect_agent_clis(&disabled)
}

/// Run detection across the built-in adapters and fold in the user's per-CLI
/// enablement (a CLI is enabled unless it is in `disabled`). Shared by
/// `list_agent_clis` and `set_agent_cli_enabled` so both return the same shape.
fn detect_agent_clis(disabled: &[AgentKind]) -> Vec<AgentCliDetection> {
    built_in_adapters()
        .into_iter()
        .map(|adapter| {
            let detection = adapter.detect();
            let executable = detection
                .executable()
                .map(|path| path.display().to_string());
            let candidates = match &detection {
                AdapterDetection::Available { .. } => adapter
                    .executable_candidates()
                    .iter()
                    .map(|candidate| (*candidate).to_owned())
                    .collect(),
                AdapterDetection::Missing { candidates } => candidates.clone(),
            };
            let kind = adapter.kind();

            AgentCliDetection {
                kind,
                display_name: adapter.display_name(),
                executable,
                candidates,
                available: detection.is_available(),
                enabled: !disabled.contains(&kind),
            }
        })
        .collect()
}

/// Switch a single agent CLI on or off. Returns the refreshed detection list
/// (so the shell store updates in one round-trip). Reverie tools (currently
/// the inter-agent bridge MCP entry and pre-turn hook) are managed in
/// lockstep with this toggle: enabling auto-installs them; disabling tears
/// them down. Both directions are best-effort and never block the toggle.
#[tauri::command]
pub(crate) fn set_agent_cli_enabled(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    request: SetAgentCliEnabledRequest,
) -> Result<Vec<AgentCliDetection>, String> {
    let snapshot = service
        .set_agent_cli_enabled(request.kind, request.enabled)
        .map_err(|err| err.to_string())?;

    if request.enabled {
        // Auto-install so a freshly-enabled CLI gets its Reverie integration
        // without a separate user action. Failure (read-only file, malformed
        // existing config, etc.) is logged and surfaced via the bridge
        // status, which the UI consults to render a retry affordance.
        if let Err(err) = install_bridge_for(&app, request.kind) {
            eprintln!("[reverie] could not install bridge for enabled CLI: {err:#}");
        }
    } else {
        // Tear down so a disabled CLI keeps nothing Reverie-managed in its
        // config. Best-effort: a failure here must not block the toggle.
        if let Err(err) = remove_bridge_for(&app, request.kind) {
            eprintln!("[reverie] could not remove bridge for disabled CLI: {err:#}");
        }
    }

    Ok(detect_agent_clis(&snapshot.workspace.disabled_agent_kinds))
}

/// Install the inter-agent bridge entries for one CLI. Unix-only.
#[cfg(unix)]
fn install_bridge_for(app: &AppHandle, kind: AgentKind) -> Result<()> {
    use crate::bridge_installer::{
        install_claude_bridge, install_codex_bridge, install_cortex_bridge,
    };
    use crate::connection_commands::resolve_bridge_binaries;
    let binaries = resolve_bridge_binaries(app)?;
    match kind {
        AgentKind::CortexCode => {
            install_cortex_bridge(&binaries)?;
        }
        AgentKind::CodexCli => {
            install_codex_bridge(&binaries)?;
        }
        AgentKind::ClaudeCode => {
            install_claude_bridge(&binaries)?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn install_bridge_for(_app: &AppHandle, _kind: AgentKind) -> Result<()> {
    Ok(())
}

/// Remove the inter-agent bridge entries for one CLI. Unix-only (the installer
/// is too); a no-op elsewhere.
#[cfg(unix)]
fn remove_bridge_for(_app: &AppHandle, kind: AgentKind) -> Result<()> {
    use crate::bridge_installer::{
        uninstall_claude_bridge, uninstall_codex_bridge, uninstall_cortex_bridge,
    };
    match kind {
        AgentKind::CortexCode => uninstall_cortex_bridge(),
        AgentKind::CodexCli => uninstall_codex_bridge(),
        AgentKind::ClaudeCode => uninstall_claude_bridge(),
    }
}

#[cfg(not(unix))]
fn remove_bridge_for(_app: &AppHandle, _kind: AgentKind) -> Result<()> {
    Ok(())
}

#[tauri::command]
pub(crate) fn choose_project_folder() -> Result<Option<ProjectFolderSelection>, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("Choose a project folder")
        .pick_folder()
    else {
        return Ok(None);
    };

    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("New project")
        .to_owned();

    Ok(Some(ProjectFolderSelection {
        name,
        path: path.display().to_string(),
    }))
}

/// Validate and normalize a path the user dropped onto the new-project surface
/// into a real project folder. Drag-drop (unlike the folder picker) hands us file
/// paths and folder paths alike, so we verify here: a dropped folder is used
/// as-is; a dropped file resolves to its containing folder; a path that does not
/// exist is rejected with a message the composer shows inline. This guarantees a
/// project is always backed by an existing directory.
#[tauri::command]
pub(crate) fn resolve_project_folder(path: String) -> Result<ProjectFolderSelection, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("No path was provided.".to_owned());
    }
    let candidate = PathBuf::from(trimmed);
    let metadata = std::fs::metadata(&candidate)
        .map_err(|_| format!("That path could not be found: {trimmed}"))?;

    let folder = if metadata.is_dir() {
        candidate
    } else {
        candidate
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .ok_or_else(|| "That file has no containing folder to use.".to_owned())?
    };

    let name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("New project")
        .to_owned();

    Ok(ProjectFolderSelection {
        name,
        path: folder.display().to_string(),
    })
}

#[tauri::command]
pub(crate) fn create_project(
    service: State<'_, WorkspaceService>,
    request: CreateProjectRequest,
) -> Result<WorkspaceSnapshot, String> {
    // Defense in depth: a project must point at a real directory. The picker and
    // the drag-drop resolver both guarantee this already, but reject here too so
    // a stale or hand-edited path can never create a file-backed project.
    if !request.path.as_os_str().is_empty() && !request.path.is_dir() {
        return Err(format!(
            "Project path is not a folder: {}",
            request.path.display()
        ));
    }
    service
        .create_project(request.name, request.path)
        .map_err(|err| err.to_string())
}

/// Add a project straight from a folder dropped onto the left panel. Strictly
/// folder-only: unlike `resolve_project_folder` (which maps a dropped file to its
/// parent so the composer can recover from a near-miss), this rejects anything
/// that is not itself an existing directory, so the sidebar drop adds exactly the
/// folder you dropped and never silently substitutes a parent. The folder's own
/// name becomes the project name. Returns the updated snapshot so the rail shows
/// the new project at once.
#[tauri::command]
pub(crate) fn create_project_from_folder(
    service: State<'_, WorkspaceService>,
    path: String,
) -> Result<WorkspaceSnapshot, String> {
    let folder = classify_dropped_folder(&path)?;
    let name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("New project")
        .to_owned();
    service
        .create_project(name, folder)
        .map_err(|err| err.to_string())
}

/// Classify a path dropped onto the left panel for use as a project folder: it
/// must be an existing directory. A file or a missing path is rejected with a
/// message the toast surfaces. Kept pure (no service state, no Tauri types) so the
/// folder-only rule can be unit-tested directly.
fn classify_dropped_folder(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("No folder was provided.".to_owned());
    }
    let candidate = PathBuf::from(trimmed);
    let metadata = std::fs::metadata(&candidate)
        .map_err(|_| format!("That folder could not be found: {trimmed}"))?;
    if !metadata.is_dir() {
        return Err("That is a file. Drop a folder to add a project.".to_owned());
    }
    Ok(candidate)
}

#[tauri::command]
pub(crate) fn create_focus(
    service: State<'_, WorkspaceService>,
    request: CreateFocusRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .create_focus(
            request.project_id,
            request.title,
            request.description,
            request.default_launch_policy,
        )
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn create_session(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    request: CreateSessionRequest,
) -> Result<WorkspaceSnapshot, String> {
    // A General (project-less) session is not tied to a folder, so Reverie
    // provisions a fresh, isolated scratch workspace for it and launches the CLI
    // there instead of whatever cwd the frontend sent. Sessions in a
    // project-backed focus keep using the project's folder.
    let snapshot = service.snapshot().map_err(|err| err.to_string())?;
    let project_id = snapshot
        .focuses
        .iter()
        .find(|focus| focus.id == request.focus_id)
        .map(|focus| focus.project_id)
        .ok_or_else(|| format!("unknown focus {}", request.focus_id))?;
    let cwd = match project_id {
        // A General (project-less) session is not tied to a folder, so Reverie
        // provisions a fresh, isolated scratch workspace for it and launches the
        // CLI there instead of whatever cwd the frontend sent.
        None => {
            let dir = provision_general_workspace(&app)?;
            // Pre-accept the CLI's folder-trust prompt for this app-created scratch
            // workspace, so a brand-new General session never opens on "do you trust
            // this folder?". Scoped to General sessions: a real project folder is the
            // user's own, and they answer that prompt themselves on first run.
            crate::agent_trust::trust_workspace(request.agent_kind, &dir);
            dir
        }
        // A project-backed session always launches in its project's own folder.
        // Derive that from the stored project record rather than trusting the cwd
        // the frontend sent, so a compromised WebView cannot point an agent at an
        // arbitrary directory on disk.
        Some(project_id) => snapshot
            .projects
            .iter()
            .find(|project| project.id == project_id)
            .map(|project| project.path.clone())
            .ok_or_else(|| {
                format!(
                    "focus {} references unknown project {project_id}",
                    request.focus_id
                )
            })?,
    };
    service
        .create_session(
            request.focus_id,
            request.title,
            request.agent_kind,
            cwd,
            request.launch_policy_override,
        )
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_session_archived(
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    request: SetSessionArchivedRequest,
) -> Result<WorkspaceSnapshot, String> {
    // Closing a session stops its agent. Reap the live process tree backend-side
    // (authoritative, independent of any frontend terminal binding) before
    // flipping the archive flag, so a dropped binding (HMR/cold reload) or a tab
    // closed from elsewhere can never leave the CLI running. Restore re-launches
    // via --resume, so "stopped" is the correct closed state.
    if request.archived {
        runtime.terminate_for_session(request.shell_session_id);
    }
    service
        .set_session_archived(request.shell_session_id, request.archived)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn remove_session(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    session_id: SessionId,
) -> Result<WorkspaceSnapshot, String> {
    // Stop any live process for this session before deleting the record, so a
    // removed session can never leave an orphaned CLI behind (the frontend may
    // have lost its terminal binding and skipped its own terminate call).
    // Capture the session's cwd before the record is gone so we can remove its
    // scratch workspace afterward (General sessions only; see
    // `cleanup_general_workspace`).
    let scratch_cwd = service.snapshot().ok().and_then(|snapshot| {
        snapshot
            .sessions
            .into_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.cwd)
    });
    reap_session_runtime(&app, &runtime, session_id);
    let snapshot = service
        .remove_session(session_id)
        .map_err(|err| err.to_string())?;
    if let Some(cwd) = scratch_cwd {
        cleanup_general_workspace(&app, &cwd);
    }
    Ok(snapshot)
}

/// Stop a session's live process and tear down its hook + bridge wiring ahead of
/// deleting its record. Shared by `remove_session` and the focus/project cascade
/// deletes, so purging a subtree can never leave an orphaned CLI running or a
/// live hook token authorizing against a now-gone session id. Does not touch the
/// record itself or its scratch workspace; the caller owns those.
fn reap_session_runtime(app: &AppHandle, runtime: &TerminalSessionRuntime, session_id: SessionId) {
    runtime.terminate_for_session(session_id);
    if let (Some(control), Some(registry)) = (
        app.try_state::<HookServerControl>(),
        app.try_state::<HookTokenRegistry>(),
    ) {
        if let Some((source, token)) = registry.take(session_id) {
            control.revoke_session(source, &token);
        }
    }
    cleanup_session_hook_config(app, session_id);
    unregister_session_from_bridge(app, session_id);
}

/// Delete the per-session hook config directory written at launch. Best-effort:
/// a leftover dir is harmless and is rewritten on the next launch, so any
/// failure only logs. The token itself is revoked separately; a
/// terminated-but-resumable session deliberately keeps its token until removal
/// or the next launch replaces it.
fn cleanup_session_hook_config(app: &AppHandle, session_id: SessionId) {
    let Ok(root) = session_hook_root(app) else {
        return;
    };
    let dir = root.join(session_id.to_string());
    if dir.exists() {
        if let Err(err) = std::fs::remove_dir_all(&dir) {
            eprintln!(
                "[reverie-hooks] failed removing session hook dir {}: {err}",
                dir.display()
            );
        }
    }
}

const REVERIE_HOME_DIR: &str = ".reverie";
const REVERIE_DEV_HOME_DIR: &str = ".reverie-dev";
const GENERAL_SESSIONS_DIR: &str = "general-sessions";
const SESSION_HOOKS_DIR: &str = "session-hooks";
const PASTED_IMAGES_DIR: &str = "pasted-images";

/// How long a pasted-image temp file lives before the boot sweeper reaps it. A
/// pasted image is only needed between landing at the prompt and the CLI reading
/// it on send, so a generous day covers a prompt left sitting open overnight.
const PASTED_IMAGE_MAX_AGE_SECS: u64 = 24 * 60 * 60;

fn cli_files_root(app: &AppHandle) -> Result<PathBuf, String> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set, so Reverie cannot create CLI files".to_owned())?;
    Ok(cli_files_root_for(
        home,
        is_dev_identifier(&app.config().identifier),
    ))
}

fn cli_files_root_for(home: PathBuf, dev_channel: bool) -> PathBuf {
    home.join(if dev_channel {
        REVERIE_DEV_HOME_DIR
    } else {
        REVERIE_HOME_DIR
    })
}

fn is_dev_identifier(identifier: &str) -> bool {
    identifier.ends_with(".dev")
}

fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("failed to create {}: {err}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(dir)
            .map_err(|err| format!("failed to stat {}: {err}", dir.display()))?
            .permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(dir, perms)
            .map_err(|err| format!("failed to chmod 0700 {}: {err}", dir.display()))?;
    }
    Ok(())
}

fn session_hook_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(cli_files_root(app)?.join(SESSION_HOOKS_DIR))
}

/// Root that holds external CLI-readable files. This deliberately lives outside
/// macOS Application Support and Caches: Claude/Codex/Cortex are separate
/// signed tools, and handing them paths inside Reverie's app-data directories
/// can trigger SystemPolicyAppData prompts.
fn general_sessions_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(cli_files_root(app)?.join(GENERAL_SESSIONS_DIR))
}

/// Directory holding temp images pasted from the clipboard. Lives under the
/// CLI-readable root (outside Application Support) for the same reason General
/// scratch workspaces do: the agent CLIs are separate signed tools, and handing
/// them a path inside Reverie's app-data dirs can trigger SystemPolicyAppData
/// prompts.
fn pasted_images_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(cli_files_root(app)?.join(PASTED_IMAGES_DIR))
}

/// Write PNG bytes to a fresh temp file in the pasted-images dir and return its
/// absolute path. The caller (the React paste handler) inserts that path at the
/// session's prompt exactly like a dropped file, so the CLI attaches the image.
fn write_pasted_png(app: &AppHandle, bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() {
        return Err("clipboard image was empty".to_owned());
    }
    let dir = pasted_images_root(app)?;
    ensure_private_dir(&dir)?;
    let path = dir.join(format!("paste-{}.png", uuid::Uuid::new_v4()));
    // Create owner-only (0600), not the umask default: a pasted image can hold
    // sensitive content, and the file lives in the user's home, not App Support.
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&path)
        .map_err(|err| format!("failed to create pasted image {}: {err}", path.display()))?;
    file.write_all(bytes)
        .map_err(|err| format!("failed to write pasted image {}: {err}", path.display()))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Read an image off the OS clipboard, persist it as a temp PNG, and return the
/// path. Returns `None` when the clipboard holds no usable image (the frontend
/// then falls back to the DOM paste event's image blob). This is the primary
/// clipboard-image paste path: it sees screenshots and TIFF data the WebView
/// clipboard does not reliably expose, and it serves the right-click Paste menu.
#[tauri::command]
pub fn read_clipboard_image(app: AppHandle) -> Result<Option<String>, String> {
    match crate::clipboard::read_clipboard_png() {
        Some(bytes) => Ok(Some(write_pasted_png(&app, &bytes)?)),
        None => Ok(None),
    }
}

/// Persist image bytes the frontend extracted from a DOM paste event (already
/// normalized to PNG) as a temp file and return the path. The fallback for the
/// rare case where the native pasteboard read comes up empty but the WebView
/// surfaced the image on the paste event.
#[tauri::command]
pub fn save_pasted_image(app: AppHandle, bytes: Vec<u8>) -> Result<String, String> {
    write_pasted_png(&app, &bytes)
}

/// Reap pasted-image temp files older than [`PASTED_IMAGE_MAX_AGE_SECS`]. Called
/// at boot so abandoned pastes (a prompt closed before sending) do not pile up.
/// Best-effort: a directory that does not exist or files that resist deletion
/// are skipped silently.
pub fn sweep_pasted_images(app: &AppHandle) {
    let Ok(dir) = pasted_images_root(app) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        // Only reap plain files; never touch a subdirectory that wanders in.
        if !metadata.is_file() {
            continue;
        }
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        let aged_out = now
            .duration_since(modified)
            .map(|age| age.as_secs() > PASTED_IMAGE_MAX_AGE_SECS)
            .unwrap_or(false);
        if aged_out {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Orientation written into every General session's scratch workspace.
const GENERAL_WORKSPACE_GUIDE: &str = "# Reverie general workspace

This is a temporary scratch workspace for a Reverie \"General\" session. It is not
tied to any project. Files you create here are ephemeral and may be removed when
this session is deleted.

If the user wants to keep this work, help them move it into a real project folder
(a folder on their computer that they choose) rather than leaving it here.
";

/// Create a fresh, isolated scratch workspace for a General session and return
/// its path. The folder token is independent of the session id (which does not
/// exist yet at create time); the session's stored cwd is the only link back. The
/// directory is seeded with a CLAUDE.md plus a relative AGENTS.md symlink so any
/// CLI launched here gets the same orientation.
fn provision_general_workspace(app: &AppHandle) -> Result<PathBuf, String> {
    let root = general_sessions_root(app)?;
    ensure_private_dir(&root)?;
    let dir = root.join(uuid::Uuid::new_v4().to_string());
    ensure_private_dir(&dir)?;
    scaffold_general_workspace(&dir).map_err(|err| {
        format!(
            "failed to scaffold general workspace {}: {err}",
            dir.display()
        )
    })?;
    Ok(dir)
}

/// Write the CLAUDE.md guide and a relative AGENTS.md symlink into a scratch
/// workspace. Idempotent: an already-present symlink is fine.
fn scaffold_general_workspace(dir: &Path) -> std::io::Result<()> {
    std::fs::write(dir.join("CLAUDE.md"), GENERAL_WORKSPACE_GUIDE)?;
    #[cfg(unix)]
    {
        let agents = dir.join("AGENTS.md");
        match std::os::unix::fs::symlink("CLAUDE.md", &agents) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Remove a General session's scratch workspace once its record is deleted.
/// Scoped to the managed general-sessions root, so a project folder (or any path
/// outside that root) is never touched. Best-effort: a leftover dir is harmless.
fn cleanup_general_workspace(app: &AppHandle, cwd: &Path) {
    let Ok(root) = general_sessions_root(app) else {
        return;
    };
    if !cwd.starts_with(&root) || !cwd.exists() {
        return;
    }
    // Drop the CLI trust entry we seeded for this scratch dir before deleting it,
    // so ~/.claude.json and ~/.codex/config.toml don't accumulate dead project
    // entries. Done while the dir still exists so its path resolves.
    crate::agent_trust::untrust_workspace(cwd);
    if let Err(err) = std::fs::remove_dir_all(cwd) {
        eprintln!(
            "[reverie-general] failed removing scratch workspace {}: {err}",
            cwd.display()
        );
    }
}

/// On boot, remove scratch workspaces under the general-sessions root that no
/// longer belong to any session (e.g. left behind if a crash interrupted
/// delete-time cleanup). Best-effort and quiet: never blocks startup.
pub(crate) fn sweep_orphan_general_sessions(app: &AppHandle, service: &WorkspaceService) {
    let Ok(root) = general_sessions_root(app) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    let Ok(snapshot) = service.snapshot() else {
        return;
    };
    let live: std::collections::HashSet<PathBuf> = snapshot
        .sessions
        .into_iter()
        .map(|session| session.cwd)
        .collect();
    let orphans: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && !live.contains(path))
        .collect();
    // Clear the seeded CLI trust entries for the orphans (one pass over each
    // config file) before deleting the dirs, so their paths still resolve.
    crate::agent_trust::untrust_workspaces(&orphans);
    for path in orphans {
        if let Err(err) = std::fs::remove_dir_all(&path) {
            eprintln!(
                "[reverie-general] failed sweeping orphan workspace {}: {err}",
                path.display()
            );
        }
    }
}

#[tauri::command]
pub(crate) fn set_session_launch_policy(
    service: State<'_, WorkspaceService>,
    request: SetSessionLaunchPolicyRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_session_launch_policy(request.session_id, request.launch_policy_override)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn mark_session_viewed(
    service: State<'_, WorkspaceService>,
    request: MarkSessionViewedRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .mark_session_viewed(request.shell_session_id, request.viewed_at)
        .map_err(|err| err.to_string())
}

/// Mark a session for follow-up (a durable "come back to this" flag the user
/// applies by hand), or clear it. Unlike `mark_session_viewed`, viewing the
/// session never clears this; only a reply (a new working turn) or an explicit
/// clear does.
#[tauri::command]
pub(crate) fn set_session_flagged_at(
    service: State<'_, WorkspaceService>,
    request: SetSessionFlaggedAtRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_session_flagged_at(request.shell_session_id, request.flagged_at)
        .map_err(|err| err.to_string())
}

/// Mark a session "done for now" (drops it out of the sidebar's Now working set
/// until its next turn), or undo it. Setting it also clears the follow-up flag
/// and stamps the session viewed.
#[tauri::command]
pub(crate) fn set_session_set_aside_at(
    service: State<'_, WorkspaceService>,
    request: SetSessionSetAsideAtRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_session_set_aside_at(request.shell_session_id, request.set_aside_at)
        .map_err(|err| err.to_string())
}

/// Answer a tool-permission request from the native approval card. Hands the
/// decision to the blocked CLI hook over the connection the hook server is
/// holding open (Claude / Codex), so the agent proceeds without ever drawing its
/// own in-TUI prompt. Returns whether the decision was delivered: `false` means
/// no hook was waiting (it already timed out, or the session answers over a
/// channel not wired here), so the UI should fall back to "respond in the
/// terminal" rather than claim success.
#[tauri::command]
pub(crate) fn resolve_permission(
    service: State<'_, WorkspaceService>,
    hook_control: State<'_, HookServerControl>,
    request: ResolvePermissionRequest,
) -> Result<bool, String> {
    let decision = match request.decision.as_str() {
        "allow" => ApprovalDecision::Allow,
        "deny" => ApprovalDecision::Deny,
        other => return Err(format!("unknown approval decision: {other}")),
    };

    // Claude and Codex answer over the connection the hook server is holding open.
    let key = (request.shell_session_id, request.request_id.clone());
    if hook_control.approvals.resolve(&key, decision) {
        return Ok(true);
    }

    // Otherwise the session may answer over a decision file it polls (Cortex,
    // which we own). Only a Cortex session with a known native id has that
    // channel; anything else falls through to "respond in the terminal".
    let snapshot = service.snapshot().map_err(|err| err.to_string())?;
    let cortex_native_id = snapshot
        .sessions
        .into_iter()
        .find(|session| session.id == request.shell_session_id)
        .filter(|session| session.agent_kind == AgentKind::CortexCode)
        .and_then(|session| session.native_session_ref)
        .and_then(|reference| reference.session_id);
    if let Some(native_id) = cortex_native_id {
        write_cortex_decision(&native_id, &request.request_id, decision)?;
        return Ok(true);
    }

    // No channel was available: the hook already timed out, or the session is not
    // wired for inline answers. The UI falls back to "respond in the terminal".
    Ok(false)
}

/// Write the external-decision file a running Cortex session polls (see
/// `resolvePermission` in cortex-mono). The path mirrors the activity contract: a
/// `control/` sibling of the session's `activity/` dir, never the activity dir
/// itself, so that surface stays one-way (Cortex writes, Reverie reads).
fn write_cortex_decision(
    native_id: &str,
    request_id: &str,
    decision: ApprovalDecision,
) -> Result<(), String> {
    let behavior = match decision {
        ApprovalDecision::Allow => "allow",
        ApprovalDecision::Deny => "deny",
    };
    let dir = cortex_home_dir()?
        .join("sessions")
        .join(native_id)
        .join("control");
    std::fs::create_dir_all(&dir).map_err(|err| format!("creating {}: {err}", dir.display()))?;
    let path = dir.join(format!("{request_id}.json"));
    let body = serde_json::json!({ "decision": behavior }).to_string();
    std::fs::write(&path, body).map_err(|err| format!("writing {}: {err}", path.display()))?;
    Ok(())
}

/// Dismiss a session's re-entry ("where we left off") header. Marks the current
/// summary dismissed so it hides; the header returns the next time the session
/// finishes a turn while the user is away.
#[tauri::command]
pub(crate) fn dismiss_session_reentry(
    service: State<'_, WorkspaceService>,
    request: DismissSessionReentryRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .dismiss_session_reentry(request.shell_session_id)
        .map_err(|err| err.to_string())
}

/// Rename a session: set or clear its user-chosen display name. An empty/blank
/// title clears the override and the session falls back to its automatic title.
#[tauri::command]
pub(crate) fn rename_session(
    service: State<'_, WorkspaceService>,
    request: RenameSessionRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .rename_session(request.session_id, request.title)
        .map_err(|err| err.to_string())
}

/// Rename a topic (focus). A topic must keep a name, so blank input is rejected.
#[tauri::command]
pub(crate) fn rename_focus(
    service: State<'_, WorkspaceService>,
    request: RenameFocusRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .rename_focus(request.focus_id, request.title)
        .map_err(|err| err.to_string())
}

/// Rename a project's display label only; the folder on disk is left untouched.
#[tauri::command]
pub(crate) fn rename_project(
    service: State<'_, WorkspaceService>,
    request: RenameProjectRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .rename_project(request.project_id, request.name)
        .map_err(|err| err.to_string())
}

/// Reveal a file or folder in Finder, selecting it. Backs the nav context menu's
/// "Reveal folder in Finder" for a session's working directory or a project's
/// folder. Runs on the trusted side via the opener plugin.
#[tauri::command]
pub(crate) fn reveal_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_workspace_default_launch_policy(
    service: State<'_, WorkspaceService>,
    request: SetWorkspaceDefaultLaunchPolicyRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_workspace_default_launch_policy(request.default_launch_policy)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_workspace_theme(
    service: State<'_, WorkspaceService>,
    request: SetWorkspaceThemeRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_workspace_theme(request.theme)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_workspace_keep_awake(
    app: tauri::AppHandle,
    service: State<'_, WorkspaceService>,
    request: SetWorkspaceKeepAwakeRequest,
) -> Result<WorkspaceSnapshot, String> {
    let snapshot = service
        .set_workspace_keep_awake(request.keep_awake_enabled, request.keep_display_awake)
        .map_err(|err| err.to_string())?;
    // Apply right away so the toggle takes effect without waiting for the next
    // session lifecycle event.
    crate::reconcile_keep_awake(&app);
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn set_workspace_default_agent_kind(
    service: State<'_, WorkspaceService>,
    request: SetWorkspaceDefaultAgentKindRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_workspace_default_agent_kind(request.default_agent_kind)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_terminal_font_size(
    service: State<'_, WorkspaceService>,
    request: SetTerminalFontSizeRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_terminal_font_size(request.terminal_font_size)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_crt_enabled(
    service: State<'_, WorkspaceService>,
    request: SetCrtEnabledRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_crt_enabled(request.crt_enabled)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_agent_fullscreen_enabled(
    service: State<'_, WorkspaceService>,
    request: SetAgentFullscreenEnabledRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_agent_fullscreen_enabled(request.kind, request.enabled)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_dispatch_settings(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    request: SetDispatchSettingsRequest,
) -> Result<WorkspaceSnapshot, String> {
    let snapshot = service
        .set_dispatch_settings(
            request.dispatch_shortcut.clone(),
            request.dispatch_default_voice,
            request.dispatch_window_x,
            request.dispatch_window_y,
        )
        .map_err(|err| err.to_string())?;
    // Re-bind the (possibly changed) accelerator. Non-fatal: the setting is
    // already persisted, and the next launch registers it regardless.
    if let Err(error) =
        crate::dispatch::reregister_dispatch_shortcut(&app, &request.dispatch_shortcut)
    {
        eprintln!("[reverie] failed to re-register dispatch shortcut: {error}");
    }
    Ok(snapshot)
}

/// Classify a dispatch request (session-less) into a routing suggestion. Runs
/// the workspace default agent's CLI at its utility-model tier through the
/// shared completion surface, off the main thread. The helper itself falls back
/// to a General route on inconsistent model output; a hard error here (e.g. the
/// CLI is missing) surfaces to the overlay, which then defaults to General.
#[tauri::command]
pub(crate) async fn classify_dispatch(
    service: State<'_, WorkspaceService>,
    request: ClassifyDispatchRequest,
) -> Result<reverie_core::DispatchRouting, String> {
    let snapshot = service.snapshot().map_err(|err| err.to_string())?;
    let engine = snapshot.workspace.default_agent_kind;
    let general_label = snapshot.workspace.general_label;
    let projects = snapshot.projects;
    let focuses = snapshot.focuses;
    let transcript = request.transcript;
    let cwd = std::env::temp_dir();
    tauri::async_runtime::spawn_blocking(move || {
        reverie_core::classify_dispatch(
            engine,
            &cwd,
            &transcript,
            &projects,
            &focuses,
            &general_label,
        )
    })
    .await
    .map_err(|err| err.to_string())?
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_sidebar_width(
    service: State<'_, WorkspaceService>,
    request: SetSidebarWidthRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_sidebar_width(request.sidebar_width)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_workspace_nav_state(
    service: State<'_, WorkspaceService>,
    request: SetWorkspaceNavStateRequest,
) -> Result<WorkspaceSnapshot, String> {
    service
        .set_workspace_nav_state(request.nav_state)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn archive_focus(
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    focus_id: FocusId,
) -> Result<WorkspaceSnapshot, String> {
    let snapshot = service
        .archive_focus(focus_id)
        .map_err(|err| err.to_string())?;
    terminate_focus_sessions(service.inner(), runtime.inner(), focus_id);
    Ok(snapshot)
}

/// Restore an archived topic (flip its own `archived` bit back). Its sessions
/// reappear via ancestry, except any that were individually archived.
#[tauri::command]
pub(crate) fn restore_focus(
    service: State<'_, WorkspaceService>,
    focus_id: FocusId,
) -> Result<WorkspaceSnapshot, String> {
    service
        .restore_focus(focus_id)
        .map_err(|err| err.to_string())
}

/// Permanently delete a topic and its sessions. Reaps each session's process and
/// hook/bridge wiring first so the purge leaves nothing orphaned.
#[tauri::command]
pub(crate) fn delete_focus(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    focus_id: FocusId,
) -> Result<WorkspaceSnapshot, String> {
    let doomed = sessions_under(&service, |session| session.focus_id == focus_id);
    for (id, _) in &doomed {
        reap_session_runtime(&app, &runtime, *id);
    }
    let snapshot = service
        .delete_focus(focus_id)
        .map_err(|err| err.to_string())?;
    for (_, cwd) in doomed {
        cleanup_general_workspace(&app, &cwd);
    }
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn archive_project(
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    project_id: ProjectId,
) -> Result<WorkspaceSnapshot, String> {
    let snapshot = service
        .archive_project(project_id)
        .map_err(|err| err.to_string())?;
    terminate_project_sessions(service.inner(), runtime.inner(), project_id);
    Ok(snapshot)
}

fn terminate_focus_sessions(
    service: &WorkspaceService,
    runtime: &TerminalSessionRuntime,
    focus_id: FocusId,
) {
    let Ok(snapshot) = service.snapshot() else {
        return;
    };
    let session_ids = snapshot
        .sessions
        .iter()
        .filter(|session| session.focus_id == focus_id)
        .map(|session| session.id);
    terminate_sessions(runtime, session_ids);
}

fn terminate_project_sessions(
    service: &WorkspaceService,
    runtime: &TerminalSessionRuntime,
    project_id: ProjectId,
) {
    let Ok(snapshot) = service.snapshot() else {
        return;
    };
    let focus_ids = snapshot
        .focuses
        .iter()
        .filter(|focus| focus.project_id == Some(project_id))
        .map(|focus| focus.id)
        .collect::<HashSet<_>>();
    let session_ids = snapshot
        .sessions
        .iter()
        .filter(|session| focus_ids.contains(&session.focus_id))
        .map(|session| session.id);
    terminate_sessions(runtime, session_ids);
}

fn terminate_sessions(
    runtime: &TerminalSessionRuntime,
    session_ids: impl Iterator<Item = SessionId>,
) {
    for session_id in session_ids.collect::<HashSet<_>>() {
        runtime.terminate_for_session(session_id);
    }
}

/// Repoint a project at a folder the user chose. This is the manual "Locate
/// folder" repair for a moved or renamed folder that auto-reconnect could not
/// follow (a cross-volume move, a deleted-then-restored folder, or a project
/// with no stored bookmark). Rejects a non-directory so a stale or hand-typed
/// path can't strand the project further. Repoints the project's session cwds so
/// they reopen in place.
#[tauri::command]
pub(crate) fn relocate_project(
    service: State<'_, WorkspaceService>,
    project_id: ProjectId,
    new_path: PathBuf,
) -> Result<WorkspaceSnapshot, String> {
    if !new_path.is_dir() {
        return Err(format!("That path is not a folder: {}", new_path.display()));
    }
    service
        .relocate_project(project_id, new_path)
        .map_err(|err| err.to_string())
}

/// Permanently delete a project together with its topics and sessions. Used by
/// the Settings purge for an archived project. Reaps each session's runtime
/// first; an archived project's sessions are already stopped, but this stays
/// defensive in case a process slipped through.
#[tauri::command]
pub(crate) fn delete_project(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    project_id: ProjectId,
) -> Result<WorkspaceSnapshot, String> {
    let focus_ids: Vec<FocusId> = service
        .snapshot()
        .ok()
        .map(|snapshot| {
            snapshot
                .focuses
                .into_iter()
                .filter(|focus| focus.project_id == Some(project_id))
                .map(|focus| focus.id)
                .collect()
        })
        .unwrap_or_default();
    let doomed = sessions_under(&service, |session| focus_ids.contains(&session.focus_id));
    for (id, _) in &doomed {
        reap_session_runtime(&app, &runtime, *id);
    }
    let snapshot = service
        .delete_project(project_id)
        .map_err(|err| err.to_string())?;
    for (_, cwd) in doomed {
        cleanup_general_workspace(&app, &cwd);
    }
    Ok(snapshot)
}

/// Collect (id, cwd) for the sessions matching `predicate` from one snapshot, so a
/// cascade delete can reap each session's runtime and clean its scratch workspace
/// after the records are gone. Returns empty if the snapshot can't be read.
fn sessions_under(
    service: &WorkspaceService,
    predicate: impl Fn(&reverie_core::domain::Session) -> bool,
) -> Vec<(SessionId, PathBuf)> {
    service
        .snapshot()
        .ok()
        .map(|snapshot| {
            snapshot
                .sessions
                .into_iter()
                .filter(|session| predicate(session))
                .map(|session| (session.id, session.cwd))
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) fn reorder_focuses(
    service: State<'_, WorkspaceService>,
    ordered_focus_ids: Vec<FocusId>,
) -> Result<WorkspaceSnapshot, String> {
    service
        .reorder_focuses(ordered_focus_ids)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn reorder_projects(
    service: State<'_, WorkspaceService>,
    ordered_project_ids: Vec<ProjectId>,
) -> Result<WorkspaceSnapshot, String> {
    service
        .reorder_projects(ordered_project_ids)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn reorder_sessions(
    service: State<'_, WorkspaceService>,
    ordered_session_ids: Vec<SessionId>,
) -> Result<WorkspaceSnapshot, String> {
    service
        .reorder_sessions(ordered_session_ids)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn move_session(
    service: State<'_, WorkspaceService>,
    session_id: SessionId,
    target_focus_id: FocusId,
    target_index: usize,
) -> Result<WorkspaceSnapshot, String> {
    service
        .move_session(session_id, target_focus_id, target_index)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn capture_cortex_session(
    service: State<'_, WorkspaceService>,
    request: CaptureCortexSessionRequest,
) -> Result<WorkspaceSnapshot, String> {
    let cortex_home = cortex_home_dir()?;
    service
        .capture_cortex_session(
            request.shell_session_id,
            request.cortex_session_id,
            request.metadata_path,
            cortex_home,
        )
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn start_session(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    request: StartSessionRequest,
    // Per-session binary frame transport. The JS side passes a `Channel`
    // (`new Channel<ArrayBuffer>()`) as `onFrame`; Tauri delivers each
    // `InvokeResponseBody::Raw(bytes)` we send as an `ArrayBuffer`. Lifecycle
    // and control events stay JSON `app.emit` (terminal_stream_started, exit,
    // failed, title, bell). See docs/technical/terminal/wire-protocol.md.
    on_frame: Channel<InvokeResponseBody>,
) -> Result<TerminalId, String> {
    let terminal_id = request.terminal_id.unwrap_or_else(TerminalId::new_v4);
    let session_id = request.session_id;
    // Reap any process still live for this session before spawning a new one. The
    // frontend only reaches start_session when it believes the session is not
    // running (no terminal binding); if the backend still holds a live process
    // for it (a binding lost to an HMR or cold reload), launching again would
    // leave two CLIs resuming the same conversation. Stop the stale one first.
    if let Some(session_id) = session_id {
        runtime.terminate_for_session(session_id);
    }
    // The caller-supplied `spawn_spec` path runs an arbitrary program, args,
    // cwd, and env. It exists only for the dev bench/proof harness, so it is
    // compiled out of release builds: a production WebView must not be able to
    // turn `start_session` into arbitrary command execution. Release launches
    // always derive the command from `build_agent_launch` below.
    #[cfg(not(debug_assertions))]
    if request.spawn_spec.is_some() {
        return Err("start_session does not accept a caller-supplied spawnSpec".to_owned());
    }

    // `agent_kind` + `folder_name` give the OSC-title worker what it needs to
    // apply this CLI's title rule and suppress folder-name defaults. The
    // caller-supplied-spec path (bench/proof) has no session, so both stay
    // `None` and the worker skips title derivation. One snapshot load builds all.
    let (mut spawn_spec, agent_kind, folder_name, injected_native_id) = match request.spawn_spec {
        Some(spawn_spec) => (spawn_spec, None, None, None),
        None => {
            let shell_session_id = session_id.ok_or_else(|| {
                "start_session requires sessionId when spawnSpec is omitted".to_owned()
            })?;
            let launch = service
                .build_agent_launch(
                    shell_session_id,
                    request.cols.unwrap_or(120),
                    request.rows.unwrap_or(32),
                    request.initial_prompt,
                )
                .map_err(|err| err.to_string())?;
            // Heal a relocated Claude session's transcript before resume. Claude
            // files transcripts under a slug of the cwd, so a renamed/moved and
            // relinked project strands the transcript under the old path's slug
            // and `claude --resume` finds nothing, quietly dropping the session
            // back to its Resume button. This makes the transcript resolvable, or
            // surfaces a clear reason when it genuinely cannot be found.
            if let Some(resume) = &launch.claude_resume {
                ensure_claude_transcript_for_resume(&resume.cwd, &resume.session_id)?;
            }
            (
                launch.spec,
                Some(launch.agent_kind),
                Some(launch.folder_name),
                launch.injected_native_id,
            )
        }
    };

    // Claude Code and Codex must keep their normal credential/config homes:
    // redirecting CLAUDE_CONFIG_DIR / CODEX_HOME makes them behave like a fresh
    // install and re-prompt for sign-in. We attach Reverie's lifecycle hooks a
    // different way that does not touch those homes (Claude: a per-session
    // `--settings` file Claude merges over the user's settings), then assert no
    // credential-home env var slipped onto the spawn.
    if let Some(shell_session_id) = session_id {
        keep_cli_auth_env_unmodified(&service, shell_session_id, &spawn_spec)
            .map_err(|err| err.to_string())?;
        crate::correlator::begin_run(&app, shell_session_id);
        if agent_kind == Some(AgentKind::ClaudeCode) {
            attach_claude_hooks(&app, shell_session_id, &mut spawn_spec);
        } else if agent_kind == Some(AgentKind::CodexCli) {
            attach_codex_hooks(&app, shell_session_id, &mut spawn_spec);
        }
    }

    // Inter-agent bridge wiring. If the connection service is managed (it
    // only is on Unix and only when `start_bridge` succeeded at startup), we
    // register this session with it and inject the three `REVERIE_*` env
    // vars so the `reverie-bridge` helper subprocess can authenticate.
    // Failures here log and continue: the session still starts, just
    // without inter-agent connection capability.
    if let Some(shell_session_id) = session_id {
        register_session_with_bridge(&app, &service, shell_session_id, &mut spawn_spec);
    }

    // The scrollback budget is a fixed 100 MB dial applied at terminal
    // construction (see ghostty::SCROLLBACK_LIMIT_BYTES, decisions.md D7), so the
    // request carries no per-session row count.
    // `spawn_session_stream` consumes the app handle; keep a clone so we can
    // nudge the frontend to refetch once the pairing is recorded.
    let app_for_record = app.clone();
    let terminal_id = runtime
        .spawn_session_stream(
            app,
            TerminalStreamRequest {
                session_id,
                terminal_id,
                spawn_spec,
                target_frames: None,
                agent_kind,
                folder_name,
                frame_channel: Some(on_frame),
            },
        )
        .map_err(|err| err.to_string())?;

    // The launch succeeded with our injected `--session-id`, so record the
    // pairing now, deterministically, instead of leaving it to a filesystem
    // guess. Idempotent with the token-bound SessionStart hook: whichever runs
    // first wins, and both carry the exact id we injected. Best-effort: a
    // failure here only means we fall back to the hook capturing the same id.
    if let (Some(shell_session_id), Some(native_id)) = (session_id, injected_native_id) {
        match service.attach_native_session_id(shell_session_id, &native_id) {
            Ok(true) => {
                let _ = app_for_record.emit("session_record_changed", ());
            }
            Ok(false) => {}
            Err(err) => {
                eprintln!("[reverie] failed to persist injected native session id: {err:#}");
            }
        }
    }

    Ok(terminal_id)
}

/// Make sure a resumed Claude session's transcript sits under its current cwd's
/// slug directory before `claude --resume` runs. Claude keys resume off the cwd,
/// so a project folder that was renamed or moved and then relinked strands the
/// transcript under the old path's slug and the resume silently fails, dropping
/// the session back to its Resume button with no explanation.
///
/// Returns a user-facing error when the transcript genuinely cannot be found, so
/// the click surfaces *why* the resume can't happen instead of failing quietly.
/// A filesystem error while healing is logged, not fatal: the spawn still
/// proceeds (Claude may resolve the transcript on its own).
fn ensure_claude_transcript_for_resume(cwd: &Path, native_session_id: &str) -> Result<(), String> {
    let Some(claude_home) = crate::terminal::runtime::claude_home_dir() else {
        // No resolvable Claude home (no HOME set): nothing to check here; let the
        // spawn proceed and fail on its own if it must.
        return Ok(());
    };
    match ensure_claude_transcript_under_cwd(&claude_home, cwd, native_session_id) {
        Ok(ClaudeTranscriptMigration::Migrated { from, to }) => {
            eprintln!(
                "[reverie] relinked Claude transcript for resume: {} -> {}",
                from.display(),
                to.display()
            );
            Ok(())
        }
        Ok(ClaudeTranscriptMigration::NotFound) => Err(format!(
            "Can't resume this Claude session: its saved conversation (transcript \
             {native_session_id}) isn't on this machine, so there's nothing to \
             resume. Start a new session to continue here."
        )),
        Ok(ClaudeTranscriptMigration::AlreadyPresent | ClaudeTranscriptMigration::Skipped) => {
            Ok(())
        }
        Err(err) => {
            eprintln!("[reverie] failed to relink Claude transcript for resume: {err:#}");
            Ok(())
        }
    }
}

#[tauri::command]
pub(crate) fn hook_server_port(info: State<'_, HookServerInfo>) -> u16 {
    info.port
}

#[tauri::command]
pub(crate) fn list_terminal_sessions(
    runtime: State<'_, TerminalSessionRuntime>,
) -> Result<Vec<TerminalSessionRecord>, String> {
    runtime.list_sessions().map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn write_terminal_input(
    runtime: State<'_, TerminalSessionRuntime>,
    terminal_id: TerminalId,
    input: String,
) -> Result<(), String> {
    runtime
        .write_input(terminal_id, input.as_bytes())
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn paste_terminal_text(
    runtime: State<'_, TerminalSessionRuntime>,
    terminal_id: TerminalId,
    text: String,
) -> Result<(), String> {
    runtime
        .paste_text(terminal_id, text)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn resize_terminal(
    runtime: State<'_, TerminalSessionRuntime>,
    terminal_id: TerminalId,
    cols: u16,
    rows: u16,
    anchor_id: Option<u64>,
    anchor_col: Option<u16>,
) -> Result<(), String> {
    let anchor = anchor_id.map(|stable_id| TerminalResizeAnchor {
        stable_id,
        col: anchor_col.unwrap_or(0),
    });
    runtime
        .resize_terminal(terminal_id, cols, rows, anchor)
        .map_err(|err| err.to_string())
}

/// Serve a contiguous band of history rows for the frontend's scroll-back
/// prefetch (decisions.md D6/D7). Returns the binary row band from
/// `wire-protocol.md`, which the frontend decodes with `decodeRowBand` and
/// merges into its mirror (only when the generation still matches). This is the
/// one place the frontend pulls rows from the backend; scrolling itself is fully
/// frontend-local with no round-trip. The bytes are returned to the WebView as
/// an `ArrayBuffer` (a Tauri `Vec<u8>` response).
///
/// Async + `spawn_blocking`: the inner call blocks on the session worker's reply
/// (the `read_rows` pin walk, which can queue behind live extracts). A synchronous
/// command would run that wait on the Tauri main thread and freeze the whole window
/// during scroll-back. Running it on the blocking pool keeps the main thread free,
/// so a slow fetch never beachballs the app. The runtime is a cheap `Arc` clone.
#[tauri::command]
pub(crate) async fn read_terminal_rows(
    runtime: State<'_, TerminalSessionRuntime>,
    terminal_id: TerminalId,
    start_id: u64,
    count: usize,
    generation: u32,
) -> Result<Vec<u8>, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        runtime.read_terminal_rows(terminal_id, start_id, count, generation)
    })
    .await
    .map_err(|err| err.to_string())?
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_terminal_frontend_active(
    runtime: State<'_, TerminalSessionRuntime>,
    terminal_id: TerminalId,
    active: bool,
) -> Result<(), String> {
    runtime
        .set_frontend_active(terminal_id, active)
        .map_err(|err| err.to_string())
}

/// Push the active shell theme's default terminal colors into the runtime.
/// Applied to future spawns + history replay, and broadcast to every live
/// terminal so a light/dark switch repaints without respawning. `foreground`
/// and `background` are `#rrggbb` hex strings.
#[tauri::command]
pub(crate) fn set_terminal_theme(
    runtime: State<'_, TerminalSessionRuntime>,
    foreground: String,
    background: String,
) -> Result<(), String> {
    let foreground = parse_hex_color(&foreground)?;
    let background = parse_hex_color(&background)?;
    runtime.set_theme_colors(foreground, background);
    Ok(())
}

/// Parse a `#rrggbb` (or `rrggbb`) hex color into a `TerminalColor`.
fn parse_hex_color(value: &str) -> Result<reverie_core::terminal::TerminalColor, String> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 {
        return Err(format!("expected a #rrggbb hex color, got {value:?}"));
    }
    let channel = |start: usize| {
        u8::from_str_radix(&hex[start..start + 2], 16)
            .map_err(|_| format!("invalid hex color {value:?}"))
    };
    Ok(reverie_core::terminal::TerminalColor {
        r: channel(0)?,
        g: channel(2)?,
        b: channel(4)?,
    })
}

#[tauri::command]
pub(crate) fn terminate_session(
    runtime: State<'_, TerminalSessionRuntime>,
    terminal_id: TerminalId,
) -> Result<(), String> {
    runtime
        .terminate_session(terminal_id)
        .map_err(|err| err.to_string())
}

/// Finalize a deliberate quit. The window-close / app-exit handlers defer the
/// quit and let the frontend confirm any in-flight agent work; once the user
/// confirms (or there is nothing to confirm), the frontend calls this. We mark
/// shutdown as begun (so the re-issued exit is not deferred again), gracefully
/// stop every live session's whole process tree, persist each session as
/// finished/restorable, then exit the app.
#[tauri::command]
pub(crate) fn confirm_quit(
    app: AppHandle,
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    shutdown: State<'_, ShutdownState>,
) -> Result<(), String> {
    shutdown.begin();
    let live_sessions = runtime.shutdown_all();
    for session_id in live_sessions {
        // child_success = true: a deliberate quit is not a failure. The status
        // becomes Restorable when a native ref exists, else Exited.
        let _ = service.mark_session_finished(session_id, true);
    }
    app.exit(0);
    Ok(())
}

/// Prepare for an updater relaunch. The frontend has already installed the new
/// bundle (via the updater plugin) and cleared the in-flight-work gate; this
/// stops every live session's process tree and marks shutdown as begun, the same
/// graceful teardown as `confirm_quit`, but WITHOUT exiting. With shutdown
/// flagged, the `restart()` the frontend issues next passes straight through the
/// exit guard instead of being deferred into another quit prompt.
#[tauri::command]
pub(crate) fn prepare_update_relaunch(
    service: State<'_, WorkspaceService>,
    runtime: State<'_, TerminalSessionRuntime>,
    shutdown: State<'_, ShutdownState>,
) -> Result<(), String> {
    shutdown.begin();
    let live_sessions = runtime.shutdown_all();
    for session_id in live_sessions {
        let _ = service.mark_session_finished(session_id, true);
    }
    Ok(())
}

// Benchmark-only commands the React perf harness still calls. They should move
// behind a dev feature and out of the default surface once the frontend drops
// `fetchGhosttyFrameSequence` / `recordRenderMetrics`.
#[tauri::command]
pub(crate) fn ghostty_frame_sequence() -> Result<GhosttyFrameSequence, String> {
    build_ghostty_frame_sequence().map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn record_render_metrics(metrics: serde_json::Value) -> Result<(), String> {
    let encoded = serde_json::to_string(&metrics).map_err(|err| err.to_string())?;
    println!("REVERIE_RENDER_METRICS {encoded}");
    Ok(())
}

/// Whether this build is the dev channel (separate bundle identifier ending in
/// `.dev`). Dev-only behaviors (the runtime Dock badge in `main`, verbose
/// terminal diagnostics below) key off this so they never run in a production
/// install, keyed off the same identifier that separates the data dir.
pub(crate) fn is_dev_channel(app: &AppHandle) -> bool {
    app.config().identifier.ends_with(".dev")
}

#[tauri::command]
pub(crate) fn record_terminal_diagnostics(
    app: AppHandle,
    events: serde_json::Value,
) -> Result<(), String> {
    // Terminal renderer diagnostics are a dev-only aid; a production install
    // should not accumulate a diagnostics log. The frontend may still send them,
    // so drop them here on any non-dev channel.
    if !is_dev_channel(&app) {
        return Ok(());
    }
    let dir = app.path().app_data_dir().map_err(|err| err.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let path = dir.join("terminal-diagnostics.jsonl");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|err| err.to_string())?;

    match events {
        serde_json::Value::Array(items) => {
            for item in items {
                let encoded = serde_json::to_string(&item).map_err(|err| err.to_string())?;
                writeln!(file, "{encoded}").map_err(|err| err.to_string())?;
            }
        }
        item => {
            let encoded = serde_json::to_string(&item).map_err(|err| err.to_string())?;
            writeln!(file, "{encoded}").map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn webview_heartbeat(health: State<'_, WebviewHealth>) {
    health.mark_heartbeat();
}

#[tauri::command]
pub(crate) fn power_status() -> crate::power::PowerStatus {
    crate::power::current_power_status()
}

/// Open a URL in the user's default browser. Outward-facing, so the scheme is
/// allowlisted to http/https here (the renderer only ever detects those, but we
/// enforce it on the trusted side too).
#[tauri::command]
pub(crate) fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    let scheme = url.to_ascii_lowercase();
    if !(scheme.starts_with("http://") || scheme.starts_with("https://")) {
        return Err(format!("Refusing to open non-http(s) URL: {url}"));
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|err| err.to_string())
}

/// Open the macOS Input Monitoring privacy pane, where the user grants the
/// permission a modifier-tap dispatch shortcut needs.
#[tauri::command]
pub(crate) fn open_input_monitoring_settings(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent",
            None::<&str>,
        )
        .map_err(|err| err.to_string())
}

/// Trigger the macOS Input Monitoring permission prompt and report whether it is
/// currently granted. Used by the dispatch settings "grant" affordance.
#[tauri::command]
pub(crate) fn request_dispatch_input_monitoring() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::dispatch_tap::request_listen_access()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// The current user's real OS home directory, reported to the web layer at
/// startup. Resolving it here (rather than hardcoding a path in the frontend)
/// is what keeps cwd display and the default working directory correct on any
/// machine. Returns an empty string when `HOME` is unset; the frontend treats
/// that as "home unknown" and falls back safely.
#[tauri::command]
pub(crate) fn system_home_dir() -> String {
    env::var_os("HOME")
        .map(|home| home.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn cortex_home_dir() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("CORTEX_HOME") {
        return Ok(PathBuf::from(path));
    }

    env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".cortex"))
        .ok_or_else(|| "HOME is not set, so Reverie cannot locate ~/.cortex".to_owned())
}

fn keep_cli_auth_env_unmodified(
    service: &WorkspaceService,
    shell_session_id: SessionId,
    spawn_spec: &TerminalSpawnSpec,
) -> Result<()> {
    let snapshot = service.snapshot()?;
    let session = snapshot
        .sessions
        .iter()
        .find(|session| session.id == shell_session_id)
        .ok_or_else(|| anyhow::anyhow!("unknown Reverie session {shell_session_id}"))?;

    assert_safe_cli_env(session.agent_kind, &spawn_spec.command.env)
}

/// Attach Reverie's per-session Claude Code lifecycle hooks to the spawn.
///
/// Mints a token, registers it with the hook server, writes a private
/// `settings.json` under Reverie's CLI files root, and appends `--settings
/// <file>` to the launch via the adapter so Claude POSTs its lifecycle hooks to
/// Reverie's localhost server. Best-effort: if the hook server is not managed
/// or the hook dir cannot be resolved, the session still launches and the
/// transcript scanner remains the capture fallback. We never set
/// `CLAUDE_CONFIG_DIR`, so `~/.claude` credentials are untouched and
/// `assert_safe_cli_env` keeps passing (the attach adds a CLI arg, not an env
/// var).
fn attach_claude_hooks(
    app: &AppHandle,
    shell_session_id: SessionId,
    spawn_spec: &mut TerminalSpawnSpec,
) {
    let (control, registry) = match (
        app.try_state::<HookServerControl>(),
        app.try_state::<HookTokenRegistry>(),
    ) {
        (Some(control), Some(registry)) => (control, registry),
        _ => return,
    };

    let config_dir = match session_hook_root(app) {
        Ok(base) => base.join(shell_session_id.to_string()).join("claude"),
        Err(err) => {
            eprintln!("[reverie-hooks] cannot resolve CLI files dir: {err}");
            return;
        }
    };

    // Write the settings file BEFORE touching the registry. If the write fails
    // we return having mutated nothing: a relaunch then keeps its prior token
    // (and a still-running prior CLI's hook coverage) instead of being left with
    // no hook integration at all.
    let token = uuid::Uuid::new_v4().to_string();
    let url = hook_url(HookSource::ClaudeCode, control.port, &token);
    let inline_settings = spawn_spec
        .command
        .args
        .windows(2)
        .position(|pair| pair[0] == "--settings" && pair[1].starts_with('{'));
    let written = match write_claude_settings(
        &config_dir,
        &url,
        inline_settings.map(|index| spawn_spec.command.args[index + 1].as_str()),
    ) {
        Ok(written) => written,
        Err(err) => {
            eprintln!("[reverie-hooks] failed writing Claude settings.json: {err}");
            return;
        }
    };

    // The write succeeded, so commit the token: revoke any token left from a
    // previous launch of this session (so a stale CLI can't keep pushing state),
    // then authorize the new one.
    if let Some((prev_source, prev_token)) =
        registry.replace(shell_session_id, HookSource::ClaudeCode, token.clone())
    {
        control.revoke_session(prev_source, &prev_token);
    }
    control.register_session(HookSource::ClaudeCode, token, shell_session_id);

    if let Some(index) = inline_settings {
        spawn_spec.command.args.drain(index..index + 2);
    }
    // The adapter owns the `--settings` flag; the shell owns the file + token.
    spawn_spec
        .command
        .args
        .extend(ClaudeCodeAdapter.hook_config_args(&written.config_file));
}

/// Attach Reverie's per-session Codex CLI lifecycle hooks to the spawn.
///
/// Codex is instrumented entirely through `-c` overrides (its highest-precedence
/// "SessionFlags" config layer): no files written, no `CODEX_HOME` redirect, and
/// additive to the user's own `~/.codex` hooks. The per-run `notify` override is
/// chained to any user notifier by the forwarder. We mint a token, register
/// it with the hook server, then inject (a) the hook definitions plus their
/// pre-computed trust state as `-c` args (so the hooks run Trusted without the
/// blunt `--dangerously-bypass-hook-trust`), and (b) the per-session token + port
/// in the spawn env, which the staged `reverie-codex-hook` forwarder reads to
/// POST each event to our localhost hook server. The token/port live in the env,
/// never the command string, so the forwarder command stays byte-identical across
/// launches (its bytes are what Codex's hook trust hash is computed over).
///
/// Best-effort: if the hook server is unmanaged or the forwarder isn't staged,
/// the session still launches. Rollout JSONL still supplies tool/interruption
/// detail and process exit remains the final backstop, but clean turn readiness
/// is unavailable. We never set `CODEX_HOME`, so `assert_safe_cli_env` passes.
fn attach_codex_hooks(
    app: &AppHandle,
    shell_session_id: SessionId,
    spawn_spec: &mut TerminalSpawnSpec,
) {
    let (control, registry) = match (
        app.try_state::<HookServerControl>(),
        app.try_state::<HookTokenRegistry>(),
    ) {
        (Some(control), Some(registry)) => (control, registry),
        _ => return,
    };

    // The hook command is the staged forwarder's absolute path, and that exact
    // string is what the trust hash is computed over. If it isn't present we
    // can't forward, so install nothing rather than dead, untrusted hooks.
    let forwarder = crate::connection_commands::locate_helper("reverie-codex-hook");
    if !forwarder.exists() {
        eprintln!(
            "[reverie-hooks] reverie-codex-hook not found at {}; Codex hooks and clean-ready notification disabled",
            forwarder.display()
        );
        return;
    }

    let token = uuid::Uuid::new_v4().to_string();

    // Commit the token: revoke any token left from a previous launch of this
    // session (so a stale forwarder can't keep pushing), then authorize the new
    // one.
    if let Some((prev_source, prev_token)) =
        registry.replace(shell_session_id, HookSource::CodexCli, token.clone())
    {
        control.revoke_session(prev_source, &prev_token);
    }
    control.register_session(HookSource::CodexCli, token.clone(), shell_session_id);

    // (a) Hook definitions + pre-seeded trust, injected as `-c` overrides.
    spawn_spec
        .command
        .args
        .extend(reverie_core::codex_hooks::codex_hook_config_args(
            &forwarder,
        ));
    // A `-c notify=...` override replaces Codex's user-level notifier for this
    // process. Preserve it out of band so our forwarder can invoke it with the
    // original JSON argument after posting the same event to Reverie.
    let forwarder_command = forwarder.to_string_lossy();
    match crate::bridge_installer::codex_notify_command() {
        Ok(Some(command))
            if command
                .first()
                .is_some_and(|part| part != forwarder_command.as_ref()) =>
        {
            match serde_json::to_string(&command) {
                Ok(encoded) => {
                    spawn_spec
                        .command
                        .env
                        .insert("REVERIE_CODEX_NOTIFY_CHAIN".to_owned(), encoded);
                }
                Err(err) => {
                    eprintln!("[reverie-hooks] failed encoding Codex notify chain: {err}");
                }
            }
        }
        Ok(_) => {}
        Err(err) => {
            eprintln!("[reverie-hooks] failed reading existing Codex notify command: {err:#}");
        }
    }
    // (b) The forwarder reads these from the env to address + authorize its POST.
    spawn_spec
        .command
        .env
        .insert("REVERIE_HOOK_PORT".to_owned(), control.port.to_string());
    spawn_spec
        .command
        .env
        .insert("REVERIE_HOOK_TOKEN".to_owned(), token);
}

/// Refuse launches that would redirect a CLI's credential or config home.
///
/// The check is a **denylist**: every other env key is allowed through. In
/// particular, the inter-agent connection bridge relies on Reverie injecting
/// `REVERIE_SESSION_ID`, `REVERIE_SESSION_SECRET`, and `REVERIE_BRIDGE_SOCK`
/// at spawn time, and those must continue to pass cleanly through this guard.
/// If credential-home keys are ever broadened, keep that contract intact: the
/// design is documented in `docs/technical/inter-agent-connections.md`.
fn assert_safe_cli_env(
    agent_kind: AgentKind,
    env: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    let forbidden_env_keys: &[&str] = match agent_kind {
        AgentKind::ClaudeCode => &["CLAUDE_CONFIG_DIR", "HOME", "XDG_CONFIG_HOME"],
        AgentKind::CodexCli => &["CODEX_HOME", "HOME", "XDG_CONFIG_HOME"],
        AgentKind::CortexCode => return Ok(()),
    };

    for key in forbidden_env_keys {
        if env.contains_key(*key) {
            return Err(anyhow::anyhow!(
                "refusing to launch {} with overridden {key}; Reverie must not redirect CLI credential homes",
                agent_kind.as_str()
            ));
        }
    }

    Ok(())
}

/// Resolve a [`SessionAddress`] from the workspace snapshot. Returns `None`
/// if the session does not exist or its focus has been dropped concurrently;
/// callers treat that the same as bridge-disabled and skip injection.
fn resolve_session_address(
    snapshot: &WorkspaceSnapshot,
    session_id: SessionId,
) -> Option<SessionAddress> {
    let session = snapshot
        .sessions
        .iter()
        .find(|session| session.id == session_id)?;
    let focus = snapshot
        .focuses
        .iter()
        .find(|focus| focus.id == session.focus_id)?;
    let project = focus
        .project_id
        .and_then(|pid| snapshot.projects.iter().find(|project| project.id == pid));
    Some(SessionAddress {
        agent_kind: session.agent_kind,
        project_id: focus.project_id,
        project_name: project.map(|p| p.name.clone()),
        focus_id: focus.id,
        focus_title: focus.title.clone(),
        session_title: session.title.clone(),
    })
}

/// Register a session with the inter-agent connection bridge and inject the
/// three `REVERIE_*` environment variables the helper needs to authenticate.
///
/// No-op when the bridge is not managed (non-Unix, or `start_bridge` failed
/// at boot). No-op when the session record cannot be resolved (transient
/// inconsistency); the session still launches, just without bridge support.
#[cfg(unix)]
fn register_session_with_bridge(
    app: &AppHandle,
    service: &WorkspaceService,
    shell_session_id: SessionId,
    spawn_spec: &mut TerminalSpawnSpec,
) {
    let Some(connection_service) = app.try_state::<Arc<ConnectionService>>() else {
        return;
    };
    let Some(bridge_info) = app.try_state::<BridgeInfo>() else {
        return;
    };
    let snapshot = match service.snapshot() {
        Ok(snapshot) => snapshot,
        Err(err) => {
            eprintln!("[reverie-bridge] snapshot for bridge wiring failed: {err}");
            return;
        }
    };
    let Some(address) = resolve_session_address(&snapshot, shell_session_id) else {
        eprintln!("[reverie-bridge] session {shell_session_id} not found in snapshot");
        return;
    };

    let secret = mint_session_secret();
    connection_service.register_session(RegisteredSession {
        session_id: shell_session_id,
        secret: secret.clone(),
        address,
    });
    spawn_spec.command.env.insert(
        "REVERIE_SESSION_ID".to_owned(),
        shell_session_id.to_string(),
    );
    spawn_spec
        .command
        .env
        .insert("REVERIE_SESSION_SECRET".to_owned(), secret);
    spawn_spec.command.env.insert(
        "REVERIE_BRIDGE_SOCK".to_owned(),
        bridge_info.socket_path.to_string_lossy().into_owned(),
    );
}

#[cfg(not(unix))]
fn register_session_with_bridge(
    _app: &AppHandle,
    _service: &WorkspaceService,
    _shell_session_id: SessionId,
    _spawn_spec: &mut TerminalSpawnSpec,
) {
}

/// Remove a session from the bridge registry. Safe to call when the bridge
/// is not enabled (no-op) or when the session was never registered
/// (`unregister_session` is idempotent in `ConnectionService`).
#[cfg(unix)]
fn unregister_session_from_bridge(app: &AppHandle, session_id: SessionId) {
    if let Some(connection_service) = app.try_state::<Arc<ConnectionService>>() {
        connection_service.unregister_session(session_id);
    }
}

#[cfg(not(unix))]
fn unregister_session_from_bridge(_app: &AppHandle, _session_id: SessionId) {}

fn build_ghostty_frame_sequence() -> Result<GhosttyFrameSequence> {
    let mut terminal = GhosttyTerminalState::new(PROOF_COLS, PROOF_ROWS)?;
    let mut frames = Vec::with_capacity((PROOF_FRAMES / 2) + 2);
    let mut output_bytes = 0_usize;

    let intro = b"\x1b[2J\x1b[H\x1b[1;36mReverie Ghostty -> Tauri frame bridge\x1b[0m\r\nreal libghostty-vt render state crossing the desktop command boundary\r\n\x1b[4mstyled text, unicode, dirty rows, cursor state\x1b[0m\r\n";
    terminal.write(intro);
    output_bytes += intro.len();
    frames.push(terminal.frame()?);

    for frame_index in 0..PROOF_FRAMES {
        let red = 96 + ((frame_index * 3) % 128) as u8;
        let green = 160 + ((frame_index * 5) % 80) as u8;
        let blue = 208 + ((frame_index * 7) % 48) as u8;
        let underline = if frame_index % 11 == 0 { "\x1b[4m" } else { "" };
        let reset_underline = if frame_index % 11 == 0 { "\x1b[0m" } else { "" };
        let line = format!(
            "\x1b[38;2;{red};{green};{blue}mghostty-tauri-frame-{frame_index:03}\x1b[0m {underline}payload: agent output stream, unicode café 🚀, dirty-row patch candidate {reset_underline}\r\n"
        );

        terminal.write(line.as_bytes());
        output_bytes += line.len();

        if frame_index % 2 == 0 {
            frames.push(terminal.frame()?);
        }
    }

    let outro = b"\x1b[5 q\r\n\x1b[1;32mghostty-tauri-frame-sequence-complete\x1b[0m\r\n";
    terminal.write(outro);
    output_bytes += outro.len();
    frames.push(terminal.frame()?);

    Ok(GhosttyFrameSequence {
        label: "libghostty-vt generated TerminalFrame sequence",
        cols: PROOF_COLS,
        rows: PROOF_ROWS,
        output_bytes,
        frames,
    })
}

#[cfg(test)]
mod cli_files_path_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn production_files_root_is_the_plain_reverie_home() {
        let root = cli_files_root_for(PathBuf::from("/Users/alex"), false);
        assert_eq!(root, PathBuf::from("/Users/alex/.reverie"));
    }

    #[test]
    fn dev_files_root_is_the_reverie_dev_home() {
        let root = cli_files_root_for(PathBuf::from("/Users/alex"), true);
        assert_eq!(root, PathBuf::from("/Users/alex/.reverie-dev"));
    }
}

#[cfg(test)]
mod address_resolution_tests {
    //! Pin the workspace-snapshot to `SessionAddress` mapping. This is the
    //! projection bridge clients see in `list_peers` and the connection
    //! banner, so a regression here would silently mislabel sessions.

    use super::*;
    use reverie_core::domain::{Focus, Project, Session, Workspace};
    use std::path::PathBuf;
    use uuid::Uuid;

    fn empty_snapshot() -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            workspace: Workspace::new("Test workspace", "General"),
            projects: vec![],
            focuses: vec![],
            sessions: vec![],
        }
    }

    #[test]
    fn resolves_session_with_focus_and_project() {
        let mut snapshot = empty_snapshot();
        let project = Project::new("Reverie", PathBuf::from("/repo"));
        let focus = Focus::for_project(project.id, "Inter-agent handoff design", 10);
        let session = Session::new(
            focus.id,
            "Claude orchestrator",
            AgentKind::ClaudeCode,
            PathBuf::from("/repo"),
        );
        let session_id = session.id;
        snapshot.projects.push(project.clone());
        snapshot.focuses.push(focus.clone());
        snapshot.sessions.push(session);

        let address = resolve_session_address(&snapshot, session_id).expect("address resolves");
        assert_eq!(address.agent_kind, AgentKind::ClaudeCode);
        assert_eq!(address.project_id, Some(project.id));
        assert_eq!(address.project_name.as_deref(), Some("Reverie"));
        assert_eq!(address.focus_id, focus.id);
        assert_eq!(address.focus_title, "Inter-agent handoff design");
        assert_eq!(address.session_title, "Claude orchestrator");
    }

    #[test]
    fn resolves_general_workspace_session_with_no_project() {
        let mut snapshot = empty_snapshot();
        let focus = Focus::general("Sketchpad", 0);
        let session = Session::new(
            focus.id,
            "Scratch",
            AgentKind::CortexCode,
            PathBuf::from("/tmp"),
        );
        let session_id = session.id;
        snapshot.focuses.push(focus.clone());
        snapshot.sessions.push(session);

        let address = resolve_session_address(&snapshot, session_id).expect("address resolves");
        assert!(address.project_id.is_none());
        assert!(address.project_name.is_none());
        assert_eq!(address.focus_id, focus.id);
    }

    #[test]
    fn returns_none_for_unknown_session() {
        let snapshot = empty_snapshot();
        assert!(resolve_session_address(&snapshot, Uuid::new_v4()).is_none());
    }

    #[test]
    fn returns_none_when_focus_is_missing() {
        // Pathological: a session referring to a focus the snapshot lacks.
        // Resolution must fail closed, not panic.
        let mut snapshot = empty_snapshot();
        let dangling_focus_id = Uuid::new_v4();
        let session = Session::new(
            dangling_focus_id,
            "S",
            AgentKind::ClaudeCode,
            PathBuf::from("/repo"),
        );
        let session_id = session.id;
        snapshot.sessions.push(session);
        assert!(resolve_session_address(&snapshot, session_id).is_none());
    }
}

#[cfg(test)]
mod env_guard_tests {
    //! Behavioral pinning for `assert_safe_cli_env`.
    //!
    //! Two things must hold for inter-agent connections to work safely:
    //!
    //! 1. Credential-home overrides for Claude Code and Codex CLI remain
    //!    refused. The product reason is in the implementation-queue's
    //!    "Claude / Codex hook integration paused for auth safety" note;
    //!    redirecting `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `HOME` /
    //!    `XDG_CONFIG_HOME` would make each CLI behave like a fresh install
    //!    and prompt for sign-in.
    //!
    //! 2. Reverie-scoped env variables (`REVERIE_SESSION_ID`,
    //!    `REVERIE_SESSION_SECRET`, `REVERIE_BRIDGE_SOCK`) pass through for
    //!    every CLI. These are the vehicle for the bridge's per-session
    //!    identity. See `docs/technical/inter-agent-connections.md`.

    use super::*;
    use std::collections::BTreeMap;

    fn env<const N: usize>(pairs: [(&str, &str); N]) -> BTreeMap<String, String> {
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    #[test]
    fn claude_refuses_each_credential_home_key() {
        for key in ["CLAUDE_CONFIG_DIR", "HOME", "XDG_CONFIG_HOME"] {
            let env = env([(key, "/tmp/anywhere")]);
            let err = assert_safe_cli_env(AgentKind::ClaudeCode, &env)
                .expect_err(&format!("Claude should refuse {key}"));
            assert!(
                err.to_string().contains(key),
                "error mentions the refused key, got {err}"
            );
        }
    }

    #[test]
    fn codex_refuses_each_credential_home_key() {
        for key in ["CODEX_HOME", "HOME", "XDG_CONFIG_HOME"] {
            let env = env([(key, "/tmp/anywhere")]);
            let err = assert_safe_cli_env(AgentKind::CodexCli, &env)
                .expect_err(&format!("Codex should refuse {key}"));
            assert!(
                err.to_string().contains(key),
                "error mentions the refused key, got {err}"
            );
        }
    }

    #[test]
    fn cortex_is_unrestricted_because_reverie_owns_its_config_home_separately() {
        // Cortex Code is the in-house adapter; Reverie can manage
        // `~/.cortex` directly without sign-in fallout. The guard is a
        // pass-through for Cortex.
        let env = env([
            ("HOME", "/tmp/anywhere"),
            ("CLAUDE_CONFIG_DIR", "/tmp/elsewhere"),
            ("CODEX_HOME", "/tmp/elsewhere"),
            ("XDG_CONFIG_HOME", "/tmp/elsewhere"),
        ]);
        assert_safe_cli_env(AgentKind::CortexCode, &env)
            .expect("Cortex guard never refuses credential-home keys");
    }

    #[test]
    fn reverie_session_id_passes_through_for_every_cli() {
        let env = env([("REVERIE_SESSION_ID", "0193abcd-ef01-7000-8000-0123456789ab")]);
        for kind in [
            AgentKind::ClaudeCode,
            AgentKind::CodexCli,
            AgentKind::CortexCode,
        ] {
            assert_safe_cli_env(kind, &env)
                .unwrap_or_else(|err| panic!("{kind:?} must permit REVERIE_SESSION_ID: {err}"));
        }
    }

    #[test]
    fn reverie_session_secret_passes_through_for_every_cli() {
        let env = env([("REVERIE_SESSION_SECRET", "deadbeefcafef00d")]);
        for kind in [
            AgentKind::ClaudeCode,
            AgentKind::CodexCli,
            AgentKind::CortexCode,
        ] {
            assert_safe_cli_env(kind, &env)
                .unwrap_or_else(|err| panic!("{kind:?} must permit REVERIE_SESSION_SECRET: {err}"));
        }
    }

    #[test]
    fn reverie_bridge_sock_passes_through_for_every_cli() {
        let env = env([("REVERIE_BRIDGE_SOCK", "/tmp/reverie/bridge.sock")]);
        for kind in [
            AgentKind::ClaudeCode,
            AgentKind::CodexCli,
            AgentKind::CortexCode,
        ] {
            assert_safe_cli_env(kind, &env)
                .unwrap_or_else(|err| panic!("{kind:?} must permit REVERIE_BRIDGE_SOCK: {err}"));
        }
    }

    #[test]
    fn all_three_reverie_env_vars_together_pass_through_for_every_cli() {
        let env = env([
            ("REVERIE_SESSION_ID", "0193abcd-ef01-7000-8000-0123456789ab"),
            ("REVERIE_SESSION_SECRET", "deadbeefcafef00d"),
            ("REVERIE_BRIDGE_SOCK", "/tmp/reverie/bridge.sock"),
        ]);
        for kind in [
            AgentKind::ClaudeCode,
            AgentKind::CodexCli,
            AgentKind::CortexCode,
        ] {
            assert_safe_cli_env(kind, &env).unwrap_or_else(|err| {
                panic!("{kind:?} must permit the full REVERIE_* trio: {err}")
            });
        }
    }

    #[test]
    fn unrelated_env_keys_pass_through_for_every_cli() {
        let env = env([("PATH", "/usr/bin"), ("LANG", "en_US.UTF-8")]);
        for kind in [
            AgentKind::ClaudeCode,
            AgentKind::CodexCli,
            AgentKind::CortexCode,
        ] {
            assert_safe_cli_env(kind, &env)
                .unwrap_or_else(|err| panic!("{kind:?} must permit unrelated vars: {err}"));
        }
    }

    #[test]
    fn empty_env_passes_for_every_cli() {
        let env = BTreeMap::new();
        for kind in [
            AgentKind::ClaudeCode,
            AgentKind::CodexCli,
            AgentKind::CortexCode,
        ] {
            assert_safe_cli_env(kind, &env)
                .unwrap_or_else(|err| panic!("{kind:?} must permit empty env: {err}"));
        }
    }

    #[test]
    fn reverie_env_vars_alongside_a_forbidden_key_still_refused() {
        // Defensive: even if a REVERIE_* var is present, a forbidden key
        // still trips the guard. This rules out a future bug where someone
        // assumes "REVERIE_* set means safe."
        let env = env([
            ("REVERIE_SESSION_ID", "abc"),
            ("CLAUDE_CONFIG_DIR", "/tmp/elsewhere"),
        ]);
        let err = assert_safe_cli_env(AgentKind::ClaudeCode, &env)
            .expect_err("forbidden key still trips guard even with REVERIE_* present");
        assert!(err.to_string().contains("CLAUDE_CONFIG_DIR"));
    }
}

#[cfg(test)]
mod dropped_folder_tests {
    //! Pin the folder-only rule for the left-panel project drop: a real
    //! directory resolves, while a file, a missing path, or a blank string is
    //! rejected with a clear message. Unlike the composer's resolver, this must
    //! never turn a dropped file into its parent folder.

    use super::classify_dropped_folder;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn accepts_an_existing_directory() {
        let dir = tempdir().expect("temp dir");
        let resolved = classify_dropped_folder(&dir.path().display().to_string())
            .expect("a real directory resolves");
        assert_eq!(
            resolved.display().to_string(),
            dir.path().display().to_string()
        );
    }

    #[test]
    fn trims_surrounding_whitespace_before_resolving() {
        let dir = tempdir().expect("temp dir");
        let padded = format!("  {}  ", dir.path().display());
        classify_dropped_folder(&padded).expect("a padded directory path still resolves");
    }

    #[test]
    fn rejects_a_file_without_substituting_its_parent() {
        let dir = tempdir().expect("temp dir");
        let file = dir.path().join("notes.txt");
        fs::write(&file, b"hi").expect("write file");
        let err = classify_dropped_folder(&file.display().to_string())
            .expect_err("a file is rejected, not mapped to its parent");
        assert!(err.contains("Drop a folder"), "unexpected message: {err}");
    }

    #[test]
    fn rejects_a_missing_path() {
        let err = classify_dropped_folder("/no/such/path/for/reverie/tests")
            .expect_err("a missing path is rejected");
        assert!(
            err.contains("could not be found"),
            "unexpected message: {err}"
        );
    }

    #[test]
    fn rejects_a_blank_path() {
        let err = classify_dropped_folder("   ").expect_err("a blank path is rejected");
        assert!(err.contains("No folder"), "unexpected message: {err}");
    }
}
