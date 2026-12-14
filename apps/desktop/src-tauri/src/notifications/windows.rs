//! Windows delivery: a WinRT toast through `tauri-winrt-notification`.
//!
//! Toasts are attributed to the AppUserModelID the NSIS installer registers on
//! Reverie's Start Menu shortcut (the bundle identifier); a `cargo run` binary
//! has none, so it borrows PowerShell's to be visible at all.
//!
//! Clicking a toast opens its session. The toast's `Activated` event fires in
//! this process (Reverie is necessarily running: it sent the toast), and the
//! handler routes to the session exactly like the macOS delegate does. Reverie
//! registers no COM activator, so a click on a toast that has already moved to
//! the notification center after Reverie restarted only launches the shortcut,
//! which restores the running window without selecting the session.
//!
//! Delivered toasts are not withdrawn when the session is handled.

use std::sync::OnceLock;

use reverie_core::domain::SessionId;
use reverie_core::notice::Notice;
use tauri_winrt_notification::{Sound, Toast};

use super::OpenSession;

static OPEN: OnceLock<OpenSession> = OnceLock::new();

pub(super) fn backend_name() -> &'static str {
    "toast"
}

pub(super) fn install(open: OpenSession) {
    let _ = OPEN.set(open);
}

pub(super) fn deliver(notice: &Notice, sound: bool, app_id: Option<&str>) {
    let app_id = app_id.unwrap_or(Toast::POWERSHELL_APP_ID).to_owned();
    let title = notice.title.clone();
    let body = notice.body.clone();
    let place = notice.subtitle.clone();
    // The settings test notice uses the nil id: nothing to open.
    let session = Some(notice.session_id).filter(|id| !id.is_nil());
    // WinRT activation can take a moment; never hold the caller's locks on it.
    std::thread::spawn(move || {
        let mut toast = Toast::new(&app_id).title(&title).text1(&body);
        if let Some(place) = &place {
            toast = toast.text2(place);
        }
        // `None` renders a silent toast; `Default` plays the system sound.
        toast = toast.sound(sound.then_some(Sound::Default));
        if let Some(session) = session {
            toast = toast.on_activated(move |_action| {
                open(session);
                Ok(())
            });
        }
        if let Err(error) = toast.show() {
            eprintln!("[reverie] toast failed: {error}");
        }
    });
}

fn open(session: SessionId) {
    if let Some(open) = OPEN.get() {
        open(session);
    }
}

pub(super) fn withdraw(_session: SessionId) {}
