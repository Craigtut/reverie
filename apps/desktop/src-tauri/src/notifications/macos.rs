//! macOS delivery.
//!
//! Bundled builds use `UNUserNotificationCenter`: notifications carry the app's
//! own name and icon, one per session (the request identifier is the session's
//! thread id, so a newer notice replaces the older one), and a click routes back
//! to the session through the center's delegate.
//!
//! The dev binary (`cargo run`) is not inside an `.app`, and
//! `UNUserNotificationCenter` raises an Objective-C exception there, which would
//! abort the process through tao. So the native path is gated on a real bundle,
//! and the dev binary falls back to `osascript`'s `display notification`: same
//! text, attributed to Script Editor, with no click routing.

use std::sync::OnceLock;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use reverie_core::domain::SessionId;
use reverie_core::notice::{Notice, notice_thread_id};

use super::OpenSession;

static OPEN: OnceLock<OpenSession> = OnceLock::new();
static NATIVE: OnceLock<bool> = OnceLock::new();

fn native() -> bool {
    *NATIVE.get_or_init(|| {
        let bundle = NSBundle::mainBundle();
        bundle.bundlePath().to_string().ends_with(".app") && bundle.bundleIdentifier().is_some()
    })
}

pub(super) fn backend_name() -> &'static str {
    if native() { "native" } else { "script" }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this type does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "ReverieNoticeDelegate"]
    struct NoticeDelegate;

    unsafe impl NSObjectProtocol for NoticeDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NoticeDelegate {
        /// Show banners even while Reverie is frontmost. The router already
        /// withholds notices while the window has focus, so whatever reaches the
        /// center here (a test notice, a notice racing a focus change) should show.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &block2::DynBlock<dyn Fn()>,
        ) {
            let identifier = response.notification().request().identifier().to_string();
            if let (Some(session), Some(open)) = (session_from_thread_id(&identifier), OPEN.get()) {
                open(session);
            }
            completion.call(());
        }
    }
);

impl NoticeDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

fn session_from_thread_id(identifier: &str) -> Option<SessionId> {
    identifier
        .strip_prefix("reverie.session.")
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
        .filter(|id| !id.is_nil())
}

pub(super) fn install(open: OpenSession) {
    let _ = OPEN.set(open);
    if !native() {
        return;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let delegate = NoticeDelegate::new();
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center holds its delegate weakly; it must live as long as the app.
    std::mem::forget(delegate);
}

pub(super) fn deliver(notice: &Notice, sound: bool, _app_id: Option<&str>) {
    if native() {
        deliver_native(notice, sound);
    } else {
        deliver_script(notice);
    }
}

pub(super) fn withdraw(session: SessionId) {
    if !native() {
        return;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let ids = NSArray::from_retained_slice(&[NSString::from_str(&notice_thread_id(session))]);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
}

fn deliver_native(notice: &Notice, sound: bool) {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&notice.title));
    if let Some(subtitle) = &notice.subtitle {
        content.setSubtitle(&NSString::from_str(subtitle));
    }
    content.setBody(&NSString::from_str(&notice.body));
    content.setThreadIdentifier(&NSString::from_str(&notice.thread_id()));
    if sound {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&notice.thread_id()),
        &content,
        None,
    );
    // Asking every time is cheap: after the user's first answer the system
    // returns it immediately without prompting. Adding inside the completion
    // means the very first notice is not lost while the prompt is up.
    let completion = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
        if !granted.as_bool() {
            return;
        }
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, None);
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &completion,
        );
}

/// Dev-binary fallback. Text is passed as arguments, never spliced into the
/// script, so an agent's message cannot inject AppleScript.
fn deliver_script(notice: &Notice) {
    const SCRIPT: &str = "on run argv
  display notification (item 3 of argv) with title (item 1 of argv) subtitle (item 2 of argv)
end run";
    let subtitle = notice.subtitle.clone().unwrap_or_default();
    let spawned = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(SCRIPT)
        .arg(&notice.title)
        .arg(&subtitle)
        .arg(&notice.body)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match spawned {
        // Reap off-thread so the caller never waits on AppleScript.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(error) => eprintln!("[reverie] notification fallback failed: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_identifiers_map_back_to_sessions() {
        let id = uuid::Uuid::new_v4();
        assert_eq!(session_from_thread_id(&notice_thread_id(id)), Some(id));
        // The settings test notice uses the nil id: nothing to open.
        assert_eq!(
            session_from_thread_id(&notice_thread_id(uuid::Uuid::nil())),
            None
        );
        assert_eq!(session_from_thread_id("something.else"), None);
    }
}
