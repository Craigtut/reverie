//! One serialized restore worker. Pending platform prompts never hold a
//! desktop lock.
use super::{
    DesktopLinks,
    installation::{Installation, Opened, Recovery},
};
use crate::{
    peers::{DesktopHost, TerminalSessionRuntime, control::OwnerControl, local_name, vault},
    state::{Shutdown, ShutdownState},
};
use device_link::{Error, ReleaseChannel};
use reverie_core::peer::link::{DesktopSessions, Owner as LinkOwner};
use reverie_persistence::SqliteWorkspaceRepository;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Manager};
use tokio::{
    runtime::Runtime,
    sync::{mpsc, oneshot},
};
use uuid::Uuid;

type NotifyNetwork = Arc<OnceLock<Box<dyn Fn() + Send + Sync>>>;

pub(crate) struct Installed {
    runtime: Mutex<Option<Runtime>>,
    requests: mpsc::Sender<Request>,
    phase: Mutex<Phase>,
    // Only spans binding and publication, never a platform prompt.
    binding: tokio::sync::Mutex<Result<(), Error>>,
    changed: NotifyNetwork,
}

enum Phase {
    Checking,
    Idle,
    Ready,
    Failed(Error),
    Missing(Recovery),
}
enum Action {
    Restore,
    Pair,
    Reset(Uuid),
}
struct Request {
    action: Action,
    reply: oneshot::Sender<Result<(), Error>>,
}

impl Installed {
    fn new(runtime: Runtime) -> (Self, mpsc::Receiver<Request>) {
        let (requests, rx) = mpsc::channel(1);
        (
            Self {
                runtime: Mutex::new(Some(runtime)),
                requests,
                phase: Mutex::new(Phase::Checking),
                changed: Arc::default(),
                binding: tokio::sync::Mutex::new(Ok(())),
            },
            rx,
        )
    }
    pub(crate) fn failure(&self) -> Option<(&'static str, Option<Uuid>)> {
        match &*self.phase.lock().unwrap() {
            Phase::Missing(recovery) => Some((
                "Reverie can’t find this computer’s device key.",
                Some(recovery.token),
            )),
            Phase::Failed(error) => Some((
                match error {
                    Error::Identity(_) => {
                        "Reverie could not access this computer’s device key. Check your system key storage and try again."
                    }
                    Error::Store => {
                        "Could not read saved devices. Check that no other copy of Reverie is using them."
                    }
                    Error::Bind | Error::Offline | Error::Route => {
                        "Could not start device links. Check local network access and try again."
                    }
                    _ => "Could not open device links. Try again.",
                },
                None,
            )),
            _ => None,
        }
    }
    pub(crate) fn checking(&self) -> bool {
        matches!(*self.phase.lock().unwrap(), Phase::Checking)
    }
    pub(super) fn idle(&self) -> bool {
        matches!(*self.phase.lock().unwrap(), Phase::Idle)
    }
    pub(super) async fn prepare(&self) -> Result<(), Error> {
        if !self.idle() {
            return Err(Error::Deferred);
        }
        self.request(Action::Pair).await
    }
    pub(crate) async fn retry(&self) -> Result<(), Error> {
        self.request(Action::Restore).await
    }
    pub(crate) async fn reset(&self, token: Uuid) -> Result<(), Error> {
        self.request(Action::Reset(token)).await
    }
    async fn request(&self, action: Action) -> Result<(), Error> {
        let (reply, done) = oneshot::channel();
        self.requests
            .try_send(Request { action, reply })
            .map_err(|_| Error::Deferred)?;
        done.await.map_err(|_| Error::Offline)?
    }
    pub(super) fn take_runtime(&self) -> Option<Runtime> {
        self.runtime.lock().unwrap().take()
    }
    fn ensure_running(&self, shutdown: &ShutdownState) -> Result<(), Error> {
        if shutdown.get() != Shutdown::Open || self.runtime.lock().unwrap().is_none() {
            return Err(Error::Offline);
        }
        Ok(())
    }
    fn begin(&self, action: Action) -> Result<Option<(Recovery, Uuid)>, Error> {
        let mut phase = self.phase.lock().unwrap();
        match (&*phase, &action) {
            (Phase::Missing(recovery), Action::Reset(token)) if recovery.token == *token => (),
            (_, Action::Reset(_)) => return Err(Error::Retired),
            (Phase::Idle, Action::Pair) | (_, Action::Restore) => (),
            (_, Action::Pair) => return Err(Error::Deferred),
        }
        let previous = std::mem::replace(&mut *phase, Phase::Checking);
        Ok(match (previous, action) {
            (Phase::Missing(recovery), Action::Reset(token)) => Some((recovery, token)),
            _ => None,
        })
    }
}

pub(crate) fn restore(app: &AppHandle) -> anyhow::Result<()> {
    start_worker(app, |app, initiated, reset| async move {
        open(&app, initiated, reset).await
    })
}

fn start_worker<R: tauri::Runtime, F: Future<Output = Result<Phase, Error>> + Send + 'static>(
    app: &AppHandle<R>,
    start: impl Fn(AppHandle<R>, bool, Option<(Recovery, Uuid)>) -> F + Send + Sync + 'static,
) -> anyhow::Result<()> {
    let runtime = crate::crash_log::device_link::runtime()?;
    let handle = runtime.handle().clone();
    let (installed, mut rx) = Installed::new(runtime);
    anyhow::ensure!(app.manage(installed), "Device links already initialized");
    let app = app.clone();
    handle.spawn(async move {
        let installed = app.state::<Installed>();
        let shutdown = app.state::<ShutdownState>();
        let open = |initiated, reset| start(app.clone(), initiated, reset);
        let _ = installed.process(&shutdown, Action::Restore, &open).await;
        while let Some(request) = rx.recv().await {
            if request.reply.is_closed() {
                continue;
            }
            let result = installed.process(&shutdown, request.action, &open).await;
            let _ = request.reply.send(result);
        }
    });
    Ok(())
}

#[cfg(all(test, feature = "device-link-loopback"))]
pub(super) fn test_recovery<R: tauri::Runtime>(
    app: &AppHandle<R>,
    restore: impl Fn(Option<(Recovery, Uuid)>) -> Result<Option<Recovery>, Error>
    + Send
    + Sync
    + 'static,
) {
    start_worker(app, move |_, initiated, reset| {
        assert!(!initiated);
        std::future::ready(restore(reset).map(|value| value.map_or(Phase::Idle, Phase::Missing)))
    })
    .unwrap();
}

impl Installed {
    async fn process<F: Future<Output = Result<Phase, Error>>>(
        &self,
        shutdown: &ShutdownState,
        action: Action,
        start: impl FnOnce(bool, Option<(Recovery, Uuid)>) -> F,
    ) -> Result<(), Error> {
        self.ensure_running(shutdown)?;
        if matches!(*self.phase.lock().unwrap(), Phase::Ready) {
            return if matches!(action, Action::Reset(_)) {
                Err(Error::Retired)
            } else {
                Ok(())
            };
        }
        let initiated = matches!(action, Action::Pair);
        let reset = self.begin(action)?;
        let result = start(initiated, reset).await;
        let mut phase = self.phase.lock().unwrap();
        match result {
            Ok(Phase::Missing(recovery)) => {
                *phase = Phase::Missing(recovery);
                Err(Error::Store)
            }
            Ok(next) => {
                *phase = next;
                Ok(())
            }
            Err(e) => {
                #[cfg(debug_assertions)]
                eprintln!("[reverie] device link startup failed ({e:?})");
                *phase = Phase::Failed(e);
                Err(e)
            }
        }
    }

    // Called after taking the runtime. No new worker can enter bind_guard.
    pub(super) async fn wait_for_binding(&self) -> Result<(), Error> {
        *self.binding.lock().await
    }

    async fn bind_guard(
        &self,
        shutdown: &ShutdownState,
    ) -> Result<tokio::sync::MutexGuard<'_, Result<(), Error>>, Error> {
        let guard = self.binding.lock().await;
        self.ensure_running(shutdown)?;
        Ok(guard)
    }
}

#[cfg(any(windows, target_os = "macos"))]
async fn observe(app: &AppHandle) -> Result<(), Error> {
    let (send, done) = oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let installed = handle.state::<Installed>();
        if installed
            .ensure_running(&handle.state::<ShutdownState>())
            .is_err()
        {
            return;
        }
        let changed = installed.changed.clone();
        let active = super::OBSERVER.with(|slot| {
            if slot.borrow().is_some() {
                return true;
            }
            let observer = super::network::Observer::start(move || {
                if let Some(callback) = changed.get() {
                    callback()
                }
            });
            let active = observer.is_some();
            slot.replace(observer);
            active
        });
        let _ = send.send(active);
    })
    .map_err(|_| Error::Offline)?;
    if done.await.unwrap_or(false) {
        Ok(())
    } else {
        Err(Error::Offline)
    }
}

async fn open(
    app: &AppHandle,
    initiated: bool,
    reset: Option<(Recovery, Uuid)>,
) -> Result<Phase, Error> {
    let local_data = app.path().local_data_dir().map_err(|_| Error::Store)?;
    let identifier = app.config().identifier.clone();
    let channel = if crate::commands::is_dev_channel(app) {
        ReleaseChannel::Development
    } else {
        ReleaseChannel::Production
    };
    let result = tokio::task::spawn_blocking(move || {
        let (device, launch) = vault::link_items(&identifier).map_err(|_| Error::Store)?;
        let root = super::installation::trust_directory(&local_data, &identifier)?;
        if let Some((recovery, token)) = reset {
            recovery.reset(&root, token, device)?;
            return Ok(Opened::Idle);
        }
        Installation::open(&root, initiated, channel, local_name(), device, launch)
    })
    .await
    .map_err(|_| Error::Store)??;
    let installation = match result {
        Opened::Idle => return Ok(Phase::Idle),
        Opened::Missing(recovery) => return Ok(Phase::Missing(recovery)),
        Opened::Ready(data) => *data,
    };
    let installed = app.state::<Installed>();
    let shutdown = app.state::<ShutdownState>();
    installed.ensure_running(&shutdown)?;
    #[cfg(any(windows, target_os = "macos"))]
    observe(app).await?;
    let mut binding = installed.bind_guard(&shutdown).await?;
    let repo = app
        .state::<Arc<SqliteWorkspaceRepository>>()
        .inner()
        .clone();
    let terminal = app.state::<TerminalSessionRuntime>();
    let host = DesktopHost {
        app: app.clone(),
        runtime: terminal.inner().clone(),
    };
    let control = OwnerControl::new(installation.grant, repo.clone(), host);
    let bridge = app
        .try_state::<Arc<reverie_core::ConnectionService>>()
        .map(|s| s.inner().clone());
    let owner = LinkOwner::new(installation.machine.id, repo, Arc::new(control), bridge);
    let (mut links, incoming) =
        DesktopLinks::bind(installation.config, installation.previews).await?;
    // Until publication or successful disposal, Quit must report incomplete cleanup.
    *binding = Err(Error::Cleanup);
    let unpublished = {
        let _guard = terminal.lifecycle.lock().unwrap();
        let runtime = installed.runtime.lock().unwrap();
        if let Some(runtime) = runtime.as_ref()
            && shutdown.get() == Shutdown::Open
        {
            let (sessions, service) = DesktopSessions::bind(links.node(), owner, incoming);
            links.sessions = Some(sessions);
            let notifier = links.node().network_notifier();
            if !app.manage(links) {
                return Err(Error::Policy);
            }
            app.state::<DesktopLinks>()
                .follow_routes(installation.routes, runtime.handle());
            let _ = installed.changed.set(Box::new(notifier));
            runtime.spawn(service);
            *binding = Ok(());
            return Ok(Phase::Ready);
        }
        links
    };
    dispose(&mut binding, unpublished.node().shutdown()).await
}

async fn dispose(
    result: &mut Result<(), Error>,
    shutdown: impl Future<Output = Result<(), Error>>,
) -> Result<Phase, Error> {
    *result = shutdown.await;
    (*result)?;
    Err(Error::Offline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i14_quit_observes_cleanup_of_unpublished_nodes() {
        for outcome in [Ok(()), Err(Error::Cleanup), Err(Error::Timeout)] {
            let runtime = Runtime::new().unwrap();
            let handle = runtime.handle().clone();
            let (installed, _) = Installed::new(runtime);
            let shutdown = ShutdownState::default();
            let mut binding = handle.block_on(installed.bind_guard(&shutdown)).unwrap();
            let _runtime = installed.take_runtime().unwrap();
            let result = handle.block_on(dispose(&mut binding, async { outcome }));
            assert_eq!(result.err(), Some(outcome.err().unwrap_or(Error::Offline)));
            drop(binding);
            assert_eq!(handle.block_on(installed.wait_for_binding()), outcome);
        }
    }

    #[test]
    fn i14_quit_during_restore_cannot_start_or_publish_a_late_listener() {
        for exit in [true, false] {
            let runtime = Runtime::new().unwrap();
            let handle = runtime.handle().clone();
            let (installed, mut requests) = Installed::new(runtime);
            let installed = Arc::new(installed);
            let shutdown = Arc::new(ShutdownState::default());
            let (entered, waiting) = std::sync::mpsc::channel();
            let (resume, paused) = std::sync::mpsc::channel();
            let worker = installed.clone();
            let state = shutdown.clone();
            let task = handle.spawn(async move {
                worker
                    .process(&state, Action::Restore, |_, _| async {
                        tokio::task::spawn_blocking(move || {
                            entered.send(()).unwrap();
                            paused
                                .recv_timeout(std::time::Duration::from_secs(6))
                                .unwrap();
                        })
                        .await
                        .unwrap();
                        let _guard = worker.bind_guard(&state).await?;
                        panic!("late restore reached bind");
                    })
                    .await
            });
            waiting
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            assert!(installed.checking() && !installed.idle());
            assert!(matches!(
                installed.begin(Action::Pair),
                Err(Error::Deferred)
            ));
            assert_eq!(handle.block_on(installed.prepare()), Err(Error::Deferred));
            assert!(matches!(
                requests.try_recv(),
                Err(mpsc::error::TryRecvError::Empty)
            ));
            if !exit {
                shutdown.set(Shutdown::Stopping);
            }
            let runtime = exit.then(|| installed.take_runtime().unwrap());
            resume.send(()).unwrap();
            assert_eq!(handle.block_on(task).unwrap(), Err(Error::Offline));
            drop(runtime);
        }
    }

    #[test]
    fn i14_startup_failure_is_retryable_and_pairing_requires_confirmed_idle() {
        let runtime = Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        let (installed, _) = Installed::new(runtime);
        let state = ShutdownState::default();
        handle.block_on(async {
            assert!(!installed.idle());
            let first = installed
                .process(&state, Action::Restore, |_, _| async {
                    Err(Error::Offline)
                })
                .await;
            assert_eq!(first, Err(Error::Offline));
            assert!(matches!(installed.failure(), Some((_, None))));
            assert!(matches!(
                installed.begin(Action::Pair),
                Err(Error::Deferred)
            ));
            installed
                .process(&state, Action::Restore, |_, _| async { Ok(Phase::Idle) })
                .await
                .unwrap();
            assert!(installed.idle());
            installed
                .process(&state, Action::Pair, |initiated, _| async move {
                    assert!(initiated);
                    Ok(Phase::Ready)
                })
                .await
                .unwrap();
            assert!(!installed.idle() && installed.failure().is_none());
        });
    }
}
