//! Per-run discovery and activity bindings belong to the desktop runtime.
use super::*;
use reverie_core::domain::NativeSessionRef;
use reverie_core::session_log::SessionLogControl;
use std::env;
use std::path::PathBuf;
pub(super) fn persist_native_session_after_launch(
    app: &AppHandle,
    session_id: Option<SessionId>,
    agent_kind: Option<AgentKind>,
    launch_started_ms: i64,
) {
    if let Some((service, session_id)) = workspace_service(app, session_id) {
        // Adapter-driven discovery: the service resolves the session's adapter
        // and attaches a native ref if one is found. Cortex uses this as an
        // exit-time backstop. Claude and Codex deliberately decline filesystem
        // identity discovery because their token-bound launch paths are exact.
        let _ = service.discover_and_attach_native_session(
            session_id,
            Some(launch_started_ms),
            agent_home_dir(agent_kind),
        );
        // A file-transport session's live-state file stops changing once the
        // process exits, so stop tailing it (the launch poll re-registers it on
        // resume). Claude uses hooks, so it has nothing registered to drop.
        if agent_kind.is_some_and(is_file_transport) {
            unregister_active_file_watch(app, &service, session_id);
        }
    }
}

/// Register a file-transport session's live-state file with the session-log
/// watcher so its changes are folded into activity. Codex (rollout) and Cortex
/// (snapshot) both flow through the one engine; Claude uses hooks, not a file.
/// No-op when the watcher control or the session's watch path is not available.
pub(super) fn register_active_file_watch(
    app: &AppHandle,
    service: &WorkspaceService,
    session_id: SessionId,
    agent_kind: AgentKind,
) {
    if !is_file_transport(agent_kind) {
        return;
    }
    let Some(control) = app.try_state::<SessionLogControl>() else {
        return;
    };
    if let Some(path) = session_watch_path(service, session_id) {
        control.register(path);
    }
}

/// Stop tailing a file-transport session's live-state file.
fn unregister_active_file_watch(
    app: &AppHandle,
    service: &WorkspaceService,
    session_id: SessionId,
) {
    let Some(control) = app.try_state::<SessionLogControl>() else {
        return;
    };
    if let Some(path) = session_watch_path(service, session_id) {
        control.unregister(path);
    }
}

/// Whether a CLI reports live state through a watched file (vs. push hooks).
fn is_file_transport(agent_kind: AgentKind) -> bool {
    matches!(agent_kind, AgentKind::CodexCli | AgentKind::CortexCode)
}

/// The on-disk file the session-log engine should watch for a session, if any.
fn session_watch_path(service: &WorkspaceService, session_id: SessionId) -> Option<PathBuf> {
    let reference = service
        .snapshot()
        .ok()?
        .sessions
        .into_iter()
        .find(|session| session.id == session_id)?
        .native_session_ref?;
    watch_path_for_ref(&reference)
}

/// Derive the live-state file to watch from a session's native ref. Codex points
/// its `metadata_path` straight at the rollout file; Cortex's points at
/// `meta.json`, so we derive the sibling `activity/state.json` snapshot. Claude
/// uses hooks, so it has no watched file.
pub(crate) fn watch_path_for_ref(reference: &NativeSessionRef) -> Option<PathBuf> {
    let metadata_path = reference.metadata_path.as_ref()?;
    match reference.kind {
        AgentKind::CodexCli => Some(metadata_path.clone()),
        AgentKind::CortexCode => Some(metadata_path.parent()?.join("activity").join("state.json")),
        AgentKind::ClaudeCode => None,
    }
}

/// Launch-time native-session capture timing. We poll frequently at first, then
/// back off and keep trying for several minutes. Codex can write its rollout
/// long after `SessionStart`, so later hook activity also retries exact-id path
/// binding after this bounded launch poll has ended.
const LAUNCH_CAPTURE_INITIAL_INTERVAL: Duration = Duration::from_millis(500);
const LAUNCH_CAPTURE_MAX_INTERVAL: Duration = Duration::from_secs(5);
const LAUNCH_CAPTURE_TOTAL_WAIT: Duration = Duration::from_secs(300);

/// CLIs whose identity must come from a token-bound launch signal. Their local
/// state directories can contain unrelated root sessions and subagents from the
/// same cwd, so filesystem discovery may enrich an exact id but never choose it.
fn requires_token_bound_identity(kind: AgentKind) -> bool {
    matches!(kind, AgentKind::ClaudeCode | AgentKind::CodexCli)
}

/// Poll adapter-driven native-session discovery for a short window after launch
/// so a session binds its native ref (and the dashboard binds its live activity)
/// as soon as the CLI has written its session file, rather than only at exit.
///
/// No-op for the bench/proof path (no session) and for adapters without
/// filesystem discovery. Best-effort and off the worker thread. The capture is
/// idempotent: whoever wins first (this poll, the Claude hook, or exit-time
/// discovery) attaches the ref, and the rest become no-ops.
pub(super) fn spawn_launch_capture_poll(
    app: AppHandle,
    runtime: TerminalSessionRuntime,
    session_id: Option<SessionId>,
    terminal_id: TerminalId,
    agent_kind: Option<AgentKind>,
    launch_started_ms: i64,
) {
    let (Some(session_id), Some(agent_kind)) = (session_id, agent_kind) else {
        return;
    };
    let Some(agent_home) = agent_home_dir(Some(agent_kind)) else {
        return;
    };

    thread::spawn(move || {
        let mut waited = Duration::ZERO;
        let mut interval = LAUNCH_CAPTURE_INITIAL_INTERVAL;
        while waited < LAUNCH_CAPTURE_TOTAL_WAIT {
            thread::sleep(interval);
            waited += interval;
            if !runtime.is_current_terminal_for_session(Some(session_id), terminal_id) {
                return;
            }
            // Back off after the initial burst so a long-lived ref-less session
            // costs only an occasional cheap discovery scan.
            interval = interval.saturating_mul(2).min(LAUNCH_CAPTURE_MAX_INTERVAL);

            let Some((service, session_id)) = workspace_service(&app, Some(session_id)) else {
                return;
            };
            // Codex captures its native id through the token-bound hook before
            // its rollout necessarily exists. Enrich only that exact id, then
            // register the watcher and title path once the file appears.
            if agent_kind == AgentKind::CodexCli
                && service
                    .backfill_codex_rollout_path(session_id, &agent_home)
                    .unwrap_or(false)
            {
                let _ = app.emit("session_record_changed", ());
                register_active_file_watch(&app, &service, session_id, agent_kind);
                crate::codex_titles::maybe_schedule_codex_title_after_capture(&app, session_id);
                return;
            }
            // Claude and Codex identity is exact or absent. Never fall through to
            // cwd + mtime discovery for either one. File transports need a
            // watchable metadata path, not just a native id.
            if requires_token_bound_identity(agent_kind) {
                if session_activity_binding_ready(&service, session_id, agent_kind) {
                    register_active_file_watch(&app, &service, session_id, agent_kind);
                    return;
                }
                continue;
            }
            match service.discover_and_attach_native_session(
                session_id,
                Some(launch_started_ms),
                Some(agent_home.clone()),
            ) {
                // Captured this iteration: tell the frontend to refetch so it
                // binds the now-live session, register the live-state watch, then
                // stop polling.
                Ok(true) => {
                    let _ = app.emit("session_record_changed", ());
                    register_active_file_watch(&app, &service, session_id, agent_kind);
                    if agent_kind == AgentKind::CodexCli {
                        crate::codex_titles::maybe_schedule_codex_title_after_capture(
                            &app, session_id,
                        );
                    }
                    return;
                }
                // The ref already exists (a resume, or a prior poll iteration
                // won). Still ensure the live-state watch is attached, then stop.
                // Otherwise the CLI has not written its file yet -> keep waiting.
                Ok(false) => {
                    if session_activity_binding_ready(&service, session_id, agent_kind) {
                        register_active_file_watch(&app, &service, session_id, agent_kind);
                        if agent_kind == AgentKind::CodexCli {
                            crate::codex_titles::maybe_schedule_codex_title_after_capture(
                                &app, session_id,
                            );
                        }
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
}

/// Retry Codex's exact-id rollout-path binding after any hook activity.
///
/// `SessionStart` can arrive hours before Codex creates or appends the rollout.
/// The later `UserPromptSubmit`, permission, or turn-complete edge is therefore
/// the authoritative signal to try again after the bounded launch poll. The
/// native id is already token-bound to the Reverie session; this only enriches
/// that existing ref and never chooses or changes identity.
pub(crate) fn refresh_codex_rollout_path_after_activity(app: &AppHandle, native_session_id: &str) {
    let Some(codex_home) = codex_home_dir() else {
        return;
    };
    let Some(service) = app.try_state::<WorkspaceService>() else {
        return;
    };
    let Ok(snapshot) = service.snapshot() else {
        return;
    };
    let Some(session_id) = snapshot.sessions.into_iter().find_map(|session| {
        let reference = session.native_session_ref.as_ref()?;
        let needs_path = reference.metadata_path.is_none()
            && reference.session_id.as_deref() == Some(native_session_id);
        (session.agent_kind == AgentKind::CodexCli && needs_path).then_some(session.id)
    }) else {
        return;
    };

    match service.backfill_codex_rollout_path(session_id, codex_home) {
        Ok(true) => {
            let _ = app.emit("session_record_changed", ());
            register_active_file_watch(app, &service, session_id, AgentKind::CodexCli);
        }
        Ok(false) => {}
        Err(error) => {
            eprintln!(
                "[reverie] failed to bind Codex rollout after hook activity for {session_id}: {error:#}"
            );
        }
    }
}

/// Repair Codex sessions that hold a native id but no rollout path.
///
/// A Codex session can hold an id-only native ref when SessionStart arrives
/// before the rollout is written. Without the rollout path the session cannot be
/// activity-watched and never generates a title. This binds the path by the exact
/// native id for every such persisted session, so the next resume watches live
/// state and titles immediately. Pure record repair: it does NOT
/// register any file watch (boot deliberately never tails persisted state files;
/// the launch path owns that), so it cannot resurrect a dead session as "working".
pub(crate) fn backfill_codex_rollout_paths(app: &AppHandle) {
    let Some(codex_home) = codex_home_dir() else {
        return;
    };
    let Some(service) = app.try_state::<WorkspaceService>() else {
        return;
    };
    let Ok(snapshot) = service.snapshot() else {
        return;
    };
    let mut repaired = 0_usize;
    for session in snapshot.sessions {
        if session.agent_kind != AgentKind::CodexCli {
            continue;
        }
        let id_only = session
            .native_session_ref
            .as_ref()
            .is_some_and(|reference| {
                reference.session_id.is_some() && reference.metadata_path.is_none()
            });
        if !id_only {
            continue;
        }
        if service
            .backfill_codex_rollout_path(session.id, &codex_home)
            .unwrap_or(false)
        {
            repaired += 1;
        }
    }
    if repaired > 0 {
        let _ = app.emit("session_record_changed", ());
    }
}

/// Whether launch-capture polling has enough binding data for this transport.
/// Hook-only CLIs only need the native id; file transports also need the
/// metadata path that points the session-log watcher at the live state file.
fn session_activity_binding_ready(
    service: &WorkspaceService,
    session_id: SessionId,
    agent_kind: AgentKind,
) -> bool {
    let Some(session) = service.snapshot().ok().and_then(|snapshot| {
        snapshot
            .sessions
            .into_iter()
            .find(|session| session.id == session_id)
    }) else {
        return true;
    };
    let Some(reference) = session.native_session_ref else {
        return false;
    };
    if is_file_transport(agent_kind) {
        watch_path_for_ref(&reference).is_some()
    } else {
        true
    }
}

/// Resolve the CLI home directory whose on-disk session records the adapter for
/// `agent_kind` knows how to scan. Returns `None` when the kind has no
/// filesystem discovery wired (Codex capture lands with the rollout watcher).
fn agent_home_dir(agent_kind: Option<AgentKind>) -> Option<PathBuf> {
    match agent_kind {
        Some(AgentKind::CortexCode) => cortex_home_dir(),
        Some(AgentKind::ClaudeCode) => claude_home_dir(),
        Some(AgentKind::CodexCli) => codex_home_dir(),
        None => None,
    }
}

pub(super) fn persist_session_title(app: &AppHandle, session_id: SessionId, title: String) {
    if let Some((service, session_id)) = workspace_service(app, Some(session_id)) {
        // TODO(bridge): the inter-agent connection registers SessionAddress with
        // the title captured at spawn; a live title change leaves that peer-facing
        // label stale. A correct refresh needs a secret-preserving
        // ConnectionService::update_session_address (naive re-register rotates the
        // live session secret). Deferred: cosmetic, Unix-only.
        let _ = service.set_session_title(session_id, title);
    }
}

fn workspace_service(
    app: &AppHandle,
    session_id: Option<SessionId>,
) -> Option<(tauri::State<'_, WorkspaceService>, SessionId)> {
    Some((app.try_state::<WorkspaceService>()?, session_id?))
}

fn cortex_home_dir() -> Option<PathBuf> {
    env::var_os("CORTEX_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::path_env::user_home().map(|home| home.join(".cortex")))
}

// Locate where Claude actually stores its transcripts, mirroring `cortex_home_dir`.
// We honor `CLAUDE_CONFIG_DIR` on purpose: the PTY spawn inherits this process's
// env (no `env_clear`), so when the user has it set, the spawned `claude` writes
// its `projects/` transcripts there, and the scanner must look in the same place.
// This is discovery only; Reverie still never *sets* `CLAUDE_CONFIG_DIR` on a
// spawn (that would redirect the credential home), which `assert_safe_cli_env`
// enforces. When the var is unset, both sides fall back to `~/.claude`.
pub(crate) fn claude_home_dir() -> Option<PathBuf> {
    env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| crate::path_env::user_home().map(|home| home.join(".claude")))
}

fn codex_home_dir() -> Option<PathBuf> {
    env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::path_env::user_home().map(|home| home.join(".codex")))
}
