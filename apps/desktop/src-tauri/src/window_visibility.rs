//! Frame delivery follows AppKit visibility, including on an inactive display.

use std::{cell::RefCell, ptr::NonNull};

use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSWindow, NSWindowDidChangeOcclusionStateNotification, NSWindowOcclusionState,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue};

use crate::terminal::runtime::TerminalSessionRuntime;

thread_local! {
    static OBSERVER: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
        const { RefCell::new(None) };
}

pub(crate) fn observe(
    window: &tauri::WebviewWindow,
    runtime: tauri::State<'_, TerminalSessionRuntime>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        MainThreadMarker::new().is_some(),
        "expected the AppKit thread"
    );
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
    OBSERVER.with(|slot| slot.replace(Some(observer)));
    runtime.set_window_visible(
        window
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible),
    );
    Ok(())
}

pub(crate) fn stop_observing() {
    if let Some(observer) = OBSERVER.with(|slot| slot.take()) {
        // SAFETY: This token was returned by the default notification center.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer.as_ref()) };
    }
}
