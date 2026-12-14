//! Frame delivery follows AppKit visibility, including on an inactive display.

use std::{cell::RefCell, ptr::NonNull};

use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSWindow, NSWindowDidChangeOcclusionStateNotification, NSWindowOcclusionState, NSWorkspace,
    NSWorkspaceScreensDidSleepNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue};
use tauri::Manager;

use crate::terminal::runtime::TerminalSessionRuntime;

type Token = Retained<ProtocolObject<dyn NSObjectProtocol>>;
thread_local! {
    static OBSERVERS: RefCell<Vec<(Retained<NSNotificationCenter>, Token)>> =
        const { RefCell::new(Vec::new()) };
}

pub(crate) fn observe(
    window: &tauri::WebviewWindow,
    runtime: tauri::State<'_, TerminalSessionRuntime>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        MainThreadMarker::new().is_some(),
        "expected the AppKit thread"
    );
    let app = window.app_handle().clone();
    // SAFETY: Tauri owns this NSWindow and we're on its main thread.
    let window = unsafe { window.ns_window()?.cast::<NSWindow>().as_ref() }
        .ok_or_else(|| anyhow::anyhow!("missing native window"))?;
    let runtime = runtime.inner().clone();
    let on_occlusion_change = RcBlock::new({
        let runtime = runtime.clone();
        move |notification: NonNull<NSNotification>| {
            // SAFETY: The notification lives through the callback. AppKit
            // access runs on the main queue supplied at registration.
            let notification = unsafe { notification.as_ref() };
            if let Some(window) = notification
                .object()
                .and_then(|object| object.downcast::<NSWindow>().ok())
            {
                runtime.set_window_visible(
                    window
                        .occlusionState()
                        .contains(NSWindowOcclusionState::Visible),
                );
            }
        }
    });
    stop_observing();
    // SAFETY: The filter is the main NSWindow. The block captures only the
    // thread-safe terminal runtime and is always called on the main queue.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowDidChangeOcclusionStateNotification),
            Some(window),
            Some(&NSOperationQueue::mainQueue()),
            &on_occlusion_change,
        )
    };
    OBSERVERS.with(|slot| {
        slot.borrow_mut()
            .push((NSNotificationCenter::defaultCenter(), observer))
    });

    // Screen sleep and switching users should release an outbound viewer.
    // Leave the workspace owner and any agents on this Mac running.
    let resumed = RcBlock::new({
        let app = app.clone();
        move |_: NonNull<NSNotification>| crate::peers::links::wake(&app)
    });
    let suspend = RcBlock::new(move |_: NonNull<NSNotification>| {
        crate::peers::suspend_viewer(&app);
    });
    {
        // A lock can leave both the display and the login session active.
        // This advisory signal can only release control, never restore it.
        let locks = objc2_foundation::NSDistributedNotificationCenter::defaultCenter();
        let token = observe_screen_lock(&locks, Some(&NSOperationQueue::mainQueue()), &suspend);
        OBSERVERS.with(|slot| slot.borrow_mut().push((locks.into_super(), token)));
    }
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: AppKit owns the names. The center retains the block, which
    // captures an owned app handle and runs on the main queue.
    unsafe {
        {
            let token = center.addObserverForName_object_queue_usingBlock(
                Some(objc2_app_kit::NSWorkspaceDidWakeNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &resumed,
            );
            OBSERVERS.with(|slot| slot.borrow_mut().push((center.clone(), token)));
        }
        for name in [
            NSWorkspaceWillSleepNotification,
            NSWorkspaceScreensDidSleepNotification,
            NSWorkspaceSessionDidResignActiveNotification,
        ] {
            let token = center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &suspend,
            );
            OBSERVERS.with(|slot| slot.borrow_mut().push((center.clone(), token)));
        }
    }
    runtime.set_window_visible(
        window
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible),
    );
    Ok(())
}

fn observe_screen_lock(
    center: &NSNotificationCenter,
    queue: Option<&NSOperationQueue>,
    suspend: &block2::DynBlock<dyn Fn(NonNull<NSNotification>)>,
) -> Token {
    // SAFETY: No object filter. The center copies the block and the callback
    // ignores the sender and notification payload.
    unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(objc2_foundation::ns_string!("com.apple.screenIsLocked")),
            None,
            queue,
            suspend,
        )
    }
}

pub(crate) fn stop_observing() {
    for (center, observer) in OBSERVERS.with(|slot| slot.take()) {
        // SAFETY: Each observer is paired with the center it came from.
        unsafe { center.removeObserver(observer.as_ref()) };
    }
}

#[cfg(test)]
#[test]
fn lock_releases_without_sleep_and_stops_with_the_observer() {
    use objc2_foundation::ns_string;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    // Private, synchronous center. Never broadcast a synthetic system event.
    let center = NSNotificationCenter::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let suspend = RcBlock::new({
        let calls = calls.clone();
        move |_: NonNull<NSNotification>| {
            calls.fetch_add(1, Ordering::SeqCst);
        }
    });
    let token = observe_screen_lock(&center, None, &suspend);
    // SAFETY: No object or payload. The token belongs to this center.
    unsafe {
        center.postNotificationName_object(ns_string!("com.apple.screenIsUnlocked"), None);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        center.postNotificationName_object(ns_string!("com.apple.screenIsLocked"), None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        center.removeObserver(token.as_ref());
        center.postNotificationName_object(ns_string!("com.apple.screenIsLocked"), None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
