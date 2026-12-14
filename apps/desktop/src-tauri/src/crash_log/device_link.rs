//! Transport dependencies can trace addresses and application callbacks can
//! panic with private data. Only the desktop adapter owns this policy.
use std::{cell::Cell, future::poll_fn};
use tracing::dispatcher::{self, Dispatch};

thread_local! {
    static PRIVATE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn private() -> bool {
    PRIVATE.try_with(Cell::get).unwrap_or(true)
}

struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        PRIVATE.set(self.0);
    }
}

/// A Tauri worker can poll unrelated tasks between polls of a command.
/// Never hold thread-local state across an await.
pub(crate) async fn command<F: Future>(work: F) -> F::Output {
    let mut work = std::pin::pin!(work);
    let quiet = Dispatch::none();
    poll_fn(|cx| {
        let _scope = Restore(PRIVATE.replace(true));
        dispatcher::with_default(&quiet, || work.as_mut().poll(cx))
    })
    .await
}

// Workers belong exclusively to
// this runtime, including Tokio's blocking pool for validators and storage.
pub(crate) fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    thread_local! {
        static GUARD: Cell<Option<dispatcher::DefaultGuard>> = const { Cell::new(None) };
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .on_thread_start(|| {
            PRIVATE.set(true);
            GUARD.set(Some(dispatcher::set_default(&Dispatch::none())));
        })
        .on_thread_stop(|| {
            GUARD.set(None);
            PRIVATE.set(false);
        })
        .build()
}
