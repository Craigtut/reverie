//! The local terminal keeps priority when another window gets focus.
//! Only hiding or minimizing the main window lets its active session yield.
use crate::terminal::runtime::TerminalSessionRuntime;
use std::cell::RefCell;
use tauri::{AppHandle, Manager};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    },
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            IsIconic, IsWindowVisible, PBT_APMSUSPEND, WM_NCDESTROY, WM_POWERBROADCAST,
            WM_WINDOWPOSCHANGED, WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT,
            WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK,
        },
    },
};

// One main window, installed and removed on the same UI thread. No raw
// pointer to Rust state is retained across calls to the window procedure.
thread_local! {
    static OWNER: RefCell<Option<AppHandle>> = const { RefCell::new(None) };
}

pub fn observe(window: &tauri::WebviewWindow) -> anyhow::Result<()> {
    let hwnd = window.hwnd()?.0;
    // SAFETY: Tauri setup runs on the thread which owns this main HWND.
    if unsafe { SetWindowSubclass(hwnd, Some(on_message), 1, 0) } == 0 {
        anyhow::bail!("could not observe the main window");
    }
    let app = window.app_handle().clone();
    OWNER.with(|slot| slot.replace(Some(app.clone())));
    update_visibility(&app, hwnd);
    // SAFETY: The main window stays registered until WM_NCDESTROY.
    if unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) } == 0 {
        anyhow::bail!("could not observe Windows session changes");
    }
    Ok(())
}

fn update_visibility(app: &AppHandle, hwnd: HWND) {
    // SAFETY: Called during setup or a message for this window.
    let visible = unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 };
    if let Some(runtime) = app.try_state::<TerminalSessionRuntime>() {
        runtime.set_window_visible(visible);
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        OWNER.with(|slot| slot.take());
        // SAFETY: Remove just the subscription and callback installed above.
        unsafe {
            WTSUnRegisterSessionNotification(hwnd);
            RemoveWindowSubclass(hwnd, Some(on_message), id);
        }
    } else if matches!(
        msg,
        WM_WTSSESSION_CHANGE | WM_POWERBROADCAST | WM_WINDOWPOSCHANGED
    ) {
        let _ = std::panic::catch_unwind(|| {
            let Some(app) = OWNER.with(|slot| slot.borrow().clone()) else {
                return;
            };
            match (msg, w as u32) {
                (WM_WINDOWPOSCHANGED, _) => update_visibility(&app, hwnd),
                (
                    WM_POWERBROADCAST,
                    windows_sys::Win32::UI::WindowsAndMessaging::PBT_APMRESUMEAUTOMATIC,
                ) => {
                    crate::peers::links::wake(&app);
                }
                (
                    WM_WTSSESSION_CHANGE,
                    WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT,
                )
                | (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
                    crate::peers::suspend_viewer(&app);
                }
                _ => {}
            }
        });
    }
    // SAFETY: Every message continues to Tauri's original window procedure.
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}
