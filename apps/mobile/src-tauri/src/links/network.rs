//! The phone's network changes. A change invalidates the node's routes and
//! restarts discovery even when the addresses look the same, then the saved
//! routes are offered again. It also cancels a pairing attempt in progress,
//! so skip the initial report of the current network.
//! Android reports from `MainActivity`, iOS from Network.framework.
use super::PhoneLinks;
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};

static APP: OnceLock<AppHandle> = OnceLock::new();

pub(crate) fn observe(app: &AppHandle) {
    let _ = APP.set(app.clone());
    #[cfg(target_os = "ios")]
    ios::start();
}

fn changed() {
    let Some(app) = APP.get().cloned() else {
        return;
    };
    #[cfg(debug_assertions)]
    eprintln!("[reverie] device link network changed");
    tauri::async_runtime::spawn(async move {
        if let Some(links) = app.try_state::<PhoneLinks>() {
            let _ = links.node().network_changed().await;
        }
    });
}

/// `MainActivity.networkChanged`, called from the default-network callback.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_com_muselab_reverie_mobile_MainActivity_networkChanged(
    _env: jni::JNIEnv,
    _activity: jni::objects::JObject,
) {
    changed();
}

#[cfg(target_os = "ios")]
mod ios {
    use block2::RcBlock;
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicBool, Ordering},
    };
    // Linked through `bundle > iOS > frameworks`: a static library's own
    // link attributes never reach Xcode's final link.
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_update_handler(
            monitor: *mut c_void,
            handler: &block2::Block<dyn Fn(*mut c_void)>,
        );
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_start(monitor: *mut c_void);
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    }

    /// The monitor runs for the life of the process.
    pub(super) fn start() {
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        // Equal addresses do not imply equal networks. Invalidate on each
        // path update after the initial one, including changes while asleep.
        let initial = AtomicBool::new(true);
        let handler = RcBlock::new(move |_path: *mut c_void| {
            if !initial.swap(false, Ordering::Relaxed) {
                super::changed();
            }
        });
        // SAFETY: the monitor copies the handler and is never released, and
        // the global queue is a process-wide constant.
        unsafe {
            let monitor = nw_path_monitor_create();
            if monitor.is_null() {
                return;
            }
            nw_path_monitor_set_update_handler(monitor, &handler);
            nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(0, 0));
            nw_path_monitor_start(monitor);
        }
    }
}
