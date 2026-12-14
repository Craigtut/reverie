//! A network change invalidates the route generation even if the addresses
//! look identical. Only the notification crosses into the node's runtime.
//! Registration and removal belong to the desktop event loop.
#[cfg(target_os = "macos")]
mod platform {
    use core_foundation::{
        array::CFArray,
        runloop::{CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes},
        string::CFString,
    };
    use system_configuration::dynamic_store::{
        SCDynamicStore, SCDynamicStoreBuilder, SCDynamicStoreCallBackContext,
    };

    pub(crate) struct Observer {
        _store: SCDynamicStore,
        source: CFRunLoopSource,
    }

    impl Observer {
        pub(crate) fn start<F: Fn() + Send + 'static>(changed: F) -> Option<Self> {
            let store = SCDynamicStoreBuilder::new("Reverie device links")
                .callback_context(SCDynamicStoreCallBackContext {
                    info: changed,
                    callout: |_, _, notify: &mut F| notify(),
                })
                .build()?;
            let keys = CFArray::from_CFTypes(&[
                CFString::new("State:/Network/Global/IPv4"),
                CFString::new("State:/Network/Global/IPv6"),
            ]);
            let patterns = CFArray::from_CFTypes(&[CFString::new(
                "State:/Network/Interface/[^/]+/(Link|AirPort|IPv4|IPv6)$",
            )]);
            if !store.set_notification_keys(&keys, &patterns) {
                return None;
            }
            let source = store.create_run_loop_source()?;
            // SAFETY: The mode is a system constant valid for the process.
            let mode = unsafe { kCFRunLoopCommonModes };
            CFRunLoop::get_current().add_source(&source, mode);
            Some(Self {
                _store: store,
                source,
            })
        }
    }

    impl Drop for Observer {
        fn drop(&mut self) {
            // SAFETY: Same system mode and event thread as registration.
            CFRunLoop::get_current().remove_source(&self.source, unsafe { kCFRunLoopCommonModes });
        }
    }
}

#[cfg(windows)]
mod platform {
    use windows::Networking::Connectivity::{NetworkInformation, NetworkStatusChangedEventHandler};

    pub(crate) struct Observer(i64);

    impl Observer {
        pub(crate) fn start(changed: impl Fn() + Send + 'static) -> Option<Self> {
            let handler = NetworkStatusChangedEventHandler::new(move |_| {
                changed();
                Ok(())
            });
            NetworkInformation::NetworkStatusChanged(&handler)
                .ok()
                .map(Self)
        }
    }
    impl Drop for Observer {
        fn drop(&mut self) {
            let _ = NetworkInformation::RemoveNetworkStatusChanged(self.0);
        }
    }
}

pub(super) use platform::Observer;

#[cfg(all(test, target_os = "macos"))]
#[test]
fn can_register_and_remove_a_network_observer() {
    for _ in 0..2 {
        drop(Observer::start(|| {}).expect("network notification registration"));
    }
}
