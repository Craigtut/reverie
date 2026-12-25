//! One network-cost signal for automatic downloads. Mobile also forwards
//! route changes to device links, skipping the initial path notification.
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};
use tauri::AppHandle;

static APP: OnceLock<AppHandle> = OnceLock::new();

pub(crate) fn observe(app: &AppHandle) {
    let _ = APP.set(app.clone());
    #[cfg(target_vendor = "apple")]
    apple::start();
    #[cfg(windows)]
    windows_cost::start();
}

#[cfg(mobile)]
fn changed() {
    let Some(app) = APP.get().cloned() else {
        return;
    };
    crate::links::network_changed(app);
}

static UNMETERED: AtomicBool = AtomicBool::new(false);

pub(crate) fn unmetered() -> bool {
    UNMETERED.load(Ordering::Acquire)
}

fn report(available: bool) {
    if UNMETERED.swap(available, Ordering::AcqRel) != available {
        if let Some(app) = APP.get() {
            crate::voice_setup::refresh(app);
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_com_muselab_reverie_mobile_MainActivity_unmeteredNetwork(
    _: jni::JNIEnv,
    _: jni::objects::JObject,
    available: jni::sys::jboolean,
) {
    report(available != 0);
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

#[cfg(target_vendor = "apple")]
mod apple {
    use block2::RcBlock;
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicBool, Ordering},
    };
    // Linked through `bundle > iOS > frameworks`: a static library's own
    // link attributes never reach Xcode's final link.
    #[cfg_attr(target_os = "macos", link(name = "Network", kind = "framework"))]
    unsafe extern "C" {
        fn nw_path_get_status(path: *mut c_void) -> i32;
        fn nw_path_uses_interface_type(path: *mut c_void, interface: i32) -> bool;
        fn nw_path_is_expensive(path: *mut c_void) -> bool;
        fn nw_path_is_constrained(path: *mut c_void) -> bool;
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
        #[cfg(mobile)]
        let initial = AtomicBool::new(true);
        let handler = RcBlock::new(move |path: *mut c_void| {
            const SATISFIED: i32 = 1;
            const CELLULAR: i32 = 2;
            // SAFETY: Network.framework retains the path for this callback.
            super::report(unsafe {
                nw_path_get_status(path) == SATISFIED
                    && !nw_path_uses_interface_type(path, CELLULAR)
                    && !nw_path_is_expensive(path)
                    && !nw_path_is_constrained(path)
            });
            #[cfg(mobile)]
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

#[cfg(windows)]
mod windows_cost {
    use windows::Networking::Connectivity::{
        NetworkConnectivityLevel, NetworkCostType, NetworkInformation,
        NetworkStatusChangedEventHandler,
    };

    fn refresh() {
        let available = NetworkInformation::GetInternetConnectionProfile().and_then(|profile| {
            let cost = profile.GetConnectionCost()?;
            Ok(
                profile.GetNetworkConnectivityLevel()? == NetworkConnectivityLevel::InternetAccess
                    && cost.NetworkCostType()? == NetworkCostType::Unrestricted
                    && !cost.Roaming()?
                    && !profile.IsWwanConnectionProfile()?,
            )
        });
        super::report(available.unwrap_or(false));
    }

    pub(super) fn start() {
        // Retained by NetworkInformation for the process lifetime.
        let handler = NetworkStatusChangedEventHandler::new(|_| {
            refresh();
            Ok(())
        });
        let _ = NetworkInformation::NetworkStatusChanged(&handler);
        refresh();
    }
}
