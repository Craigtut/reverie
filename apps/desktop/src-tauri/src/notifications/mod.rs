//! System notifications for "a session needs you".
//!
//! Policy (which changes notify, preferences, cooldown) lives in
//! [`reverie_core::notice`]. This module is the desktop's side of it: it owns the
//! [`NoticeRouter`], composes notices from workspace records, registers the OS
//! notification sink, and routes a click on a notification back to its session.
//!
//! The OS sink stays quiet while the Reverie window has focus: the in-app state
//! (the amber dot, the Now list, the session banner) already says it, and a
//! banner on top of the app you are looking at is noise. A future mobile push
//! sink registers on the same router and makes its own presence decision.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

pub(crate) mod commands;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use reverie_core::WorkspaceService;
use reverie_core::activity::ActivityState;
use reverie_core::attention::SessionAttention;
use reverie_core::domain::{SessionId, WorkspaceSnapshot};
use reverie_core::notice::{
    Notice, NoticeKind, NoticePreferences, NoticeRouter, NoticeSink, policy,
};
use reverie_core::time::now_iso8601;
use tauri::{AppHandle, Emitter, Manager};

/// Frontend event: the user clicked a notification; select this session.
pub(crate) const OPEN_SESSION_EVENT: &str = "notice_open_session";

/// Managed state: the router plus the main window's focus.
pub(crate) struct Notifications {
    router: Arc<NoticeRouter>,
    focused: Arc<AtomicBool>,
}

impl Notifications {
    pub(crate) fn router(&self) -> &NoticeRouter {
        &self.router
    }
}

/// Build the router from the stored preferences, register the OS sink, and
/// manage the result. Call once during setup, before the bridge and the activity
/// drains start delivering events.
pub(crate) fn install(app: &AppHandle, preferences: NoticePreferences) {
    let router = Arc::new(NoticeRouter::new(preferences));
    let focused = Arc::new(AtomicBool::new(true));
    let opener = app.clone();
    platform::install(Box::new(move |session| open_session(&opener, session)));
    router.add_sink(Arc::new(DesktopSink {
        focused: focused.clone(),
        app_id: platform_app_id(app),
    }));
    app.manage(Notifications { router, focused });
}

/// Track the main window's focus (from the window event loop). Focus changes are
/// cached rather than queried at delivery time: querying the window from the
/// activity spine would hop to the main thread while holding its ordering lock.
pub(crate) fn set_window_focused(app: &AppHandle, focused: bool) {
    if let Some(state) = app.try_state::<Notifications>() {
        state.focused.store(focused, Ordering::Relaxed);
    }
}

/// An activity snapshot was accepted for `session_id`. Notify if the move from
/// `prior` to `next` is notice-worthy.
pub(crate) fn on_activity(
    app: &AppHandle,
    service: &WorkspaceService,
    session_id: SessionId,
    prior: Option<&ActivityState>,
    next: &ActivityState,
) {
    let Some(state) = app.try_state::<Notifications>() else {
        return;
    };
    let now = reverie_core::time::iso8601_to_epoch_millis(&now_iso8601()).unwrap_or_default();
    let Some(kind) = policy::activity_notice(prior, next, now) else {
        return;
    };
    // Skip the snapshot load when the user has this kind turned off.
    if !state.router.preferences().allows(kind) {
        return;
    }
    let detail = policy::activity_detail(next, kind);
    if let Some(notice) = compose(service, session_id, kind, detail.as_deref()) {
        state.router.publish(&notice);
    }
}

/// An agent raised attention on its session.
pub(crate) fn on_attention(
    app: &AppHandle,
    service: &WorkspaceService,
    session_id: SessionId,
    attention: &SessionAttention,
) {
    let Some(state) = app.try_state::<Notifications>() else {
        return;
    };
    if let Some(notice) = compose(
        service,
        session_id,
        NoticeKind::AgentAttention,
        Some(&attention.message),
    ) {
        state.router.publish(&notice);
    }
}

/// The user handled this session (viewed it, dismissed its attention): take
/// its notification out of the OS tray.
pub(crate) fn withdraw(app: &AppHandle, session_id: SessionId) {
    if let Some(state) = app.try_state::<Notifications>() {
        state.router.withdraw(session_id);
    }
}

fn compose(
    service: &WorkspaceService,
    session_id: SessionId,
    kind: NoticeKind,
    detail: Option<&str>,
) -> Option<Notice> {
    let snapshot = match service.snapshot() {
        Ok(snapshot) => snapshot,
        Err(error) => {
            eprintln!("[reverie] notice skipped, snapshot failed: {error:#}");
            return None;
        }
    };
    let (title, subtitle) = describe(&snapshot, session_id)?;
    Some(Notice::compose(
        session_id,
        kind,
        title,
        subtitle,
        detail,
        now_iso8601(),
    ))
}

/// The session's display name and where it lives ("Project / Topic"). `None`
/// for a missing or archived session: nothing to send the user to.
fn describe(
    snapshot: &WorkspaceSnapshot,
    session_id: SessionId,
) -> Option<(String, Option<String>)> {
    let session = snapshot.sessions.iter().find(|s| s.id == session_id)?;
    if snapshot.effectively_archived(session) != Some(false) {
        return None;
    }
    let title = session
        .custom_title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| session.title.clone());
    let focus = snapshot.focuses.iter().find(|f| f.id == session.focus_id);
    let place = focus.map(|focus| {
        let parent = focus
            .project_id
            .and_then(|id| snapshot.projects.iter().find(|p| p.id == id))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| snapshot.workspace.general_label.clone());
        format!("{parent} / {}", focus.title)
    });
    Some((title, place))
}

/// Bring Reverie forward on the clicked session. The frontend owns navigation.
fn open_session(app: &AppHandle, session_id: SessionId) {
    crate::tray::restore(app);
    if let Err(error) = app.emit(
        OPEN_SESSION_EVENT,
        serde_json::json!({ "sessionId": session_id }),
    ) {
        eprintln!("[reverie] failed to emit notice click: {error}");
    }
}

/// The Windows AppUserModelID notifications are attributed to. Installed builds
/// register the bundle identifier on their Start Menu shortcut; a `cargo run`
/// dev binary has no registration, so it borrows PowerShell's (the platform
/// sink's default) to be visible at all.
fn platform_app_id(app: &AppHandle) -> Option<String> {
    let in_target_dir = std::env::current_exe()
        .ok()
        .is_some_and(|exe| exe.components().any(|c| c.as_os_str() == "target"));
    (!in_target_dir).then(|| app.config().identifier.clone())
}

struct DesktopSink {
    focused: Arc<AtomicBool>,
    app_id: Option<String>,
}

impl NoticeSink for DesktopSink {
    fn deliver(&self, notice: &Notice, preferences: &NoticePreferences) {
        if self.focused.load(Ordering::Relaxed) {
            return;
        }
        platform::deliver(notice, preferences.sound, self.app_id.as_deref());
    }

    fn withdraw(&self, session_id: SessionId) {
        platform::withdraw(session_id);
    }
}

/// Send a sample notice straight to the OS, bypassing preferences, cooldown and
/// focus (the user is looking at Settings when they press the button). On macOS
/// the first call is also what raises the permission prompt.
pub(crate) fn send_test(app: &AppHandle) -> &'static str {
    let notice = Notice::compose(
        uuid::Uuid::nil(),
        NoticeKind::AgentAttention,
        "Reverie".to_owned(),
        None,
        Some("Notifications are on. Sessions that need you will show up here."),
        now_iso8601(),
    );
    platform::deliver(&notice, true, platform_app_id(app).as_deref());
    platform::backend_name()
}

type OpenSession = Box<dyn Fn(SessionId) + Send + Sync>;

#[cfg(target_os = "macos")]
use self::macos as platform;
#[cfg(windows)]
use self::windows as platform;

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use super::*;
    pub(super) fn install(_: OpenSession) {}
    pub(super) fn deliver(_: &Notice, _: bool, _: Option<&str>) {}
    pub(super) fn withdraw(_: SessionId) {}
    pub(super) fn backend_name() -> &'static str {
        "unsupported"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reverie_core::domain::{AgentKind, Focus, Project, Session, Workspace};

    fn snapshot() -> (WorkspaceSnapshot, SessionId, SessionId) {
        let workspace = Workspace::new("Workspace", "General");
        let project = Project::new("Reverie", std::path::PathBuf::from("/repo"));
        let focus = |title: &str, project_id| Focus {
            id: uuid::Uuid::new_v4(),
            project_id,
            title: title.to_owned(),
            description: None,
            sort_order: 0,
            archived: false,
            default_launch_policy: None,
        };
        let topic = focus("Notifications", Some(project.id));
        let general = focus("Scratch", None);
        let mut named = Session::new(
            topic.id,
            "Claude Code",
            AgentKind::ClaudeCode,
            "/repo".into(),
        );
        named.custom_title = Some("Wire the sink".into());
        let loose = Session::new(general.id, "Codex", AgentKind::CodexCli, "/tmp".into());
        let ids = (named.id, loose.id);
        (
            WorkspaceSnapshot {
                workspace,
                projects: vec![project],
                focuses: vec![topic, general],
                sessions: vec![named, loose],
            },
            ids.0,
            ids.1,
        )
    }

    #[test]
    fn describes_a_session_by_name_and_place() {
        let (snapshot, named, loose) = snapshot();
        assert_eq!(
            describe(&snapshot, named),
            Some((
                "Wire the sink".to_owned(),
                Some("Reverie / Notifications".to_owned())
            ))
        );
        assert_eq!(
            describe(&snapshot, loose),
            Some(("Codex".to_owned(), Some("General / Scratch".to_owned())))
        );
        assert_eq!(describe(&snapshot, uuid::Uuid::new_v4()), None);
    }
}
