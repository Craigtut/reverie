mod ipc;
mod phone;
mod screen;
use super::*;
use crate::peers::control::{OwnerControl, RunHost};
use reverie_core::{
    Project, Session, Workspace, WorkspaceRepository,
    peer::{
        Controller, LaunchGrant, Permit, Terminal,
        link::{Attach, DesktopSessions, Owner},
    },
    workspace_service::AgentLaunch,
};
use reverie_peer::{Approval, Command, Run, Status, Viewer, Viewing};
use reverie_persistence::{PeerKey, PeerStatus, SqliteWorkspaceRepository};
use std::sync::{Mutex as StdMutex, OnceLock, Weak};
use tokio::task::JoinHandle;

#[derive(Default)]
struct Delivery {
    screen: OnceLock<Arc<screen::Screen>>,
    calls: StdMutex<Vec<(Uuid, bool)>>,
    committed: tokio::sync::Notify,
    pause: StdMutex<Option<std::sync::mpsc::Receiver<()>>>,
}

struct ObservedControl(OwnerControl<Host>, Arc<Delivery>);

impl Controller for ObservedControl {
    fn describe(
        &self,
        connection: Uuid,
        snapshot: &reverie_core::WorkspaceSnapshot,
    ) -> reverie_peer::Control {
        let mut control = self.0.describe(connection, snapshot);
        if let Some(screen) = self.1.screen.get() {
            control.runs.push(screen.run);
        }
        control
    }

    fn link_attach(&self, request: Attach<'_>) -> Result<Box<dyn Terminal>, Error> {
        self.1.screen.get().ok_or(Error::Policy)?.attach(request)
    }

    fn handle(
        &self,
        permit: Permit<'_>,
        operation: Uuid,
        action: Option<reverie_peer::Action>,
    ) -> reverie_peer::Receipt {
        let mutation = action.is_some();
        self.1.calls.lock().unwrap().push((operation, mutation));
        let receipt = self.0.handle(permit, operation, action);
        if mutation && let Some(wait) = self.1.pause.lock().unwrap().take() {
            assert!(receipt.status == Status::TopicCreated);
            self.1.committed.notify_one();
            wait.recv_timeout(Duration::from_secs(12)).unwrap();
        }
        receipt
    }
}

// Only workspace edits are expected. No terminal or CLI process is provisioned.
#[derive(Default)]
struct Host {
    lifecycle: StdMutex<()>,
    notify: Arc<OnceLock<Weak<Owner>>>,
}

impl RunHost for Host {
    fn provision_general(&self) -> anyhow::Result<std::path::PathBuf> {
        unreachable!()
    }
    fn changed(&self) {
        self.notify.get().unwrap().upgrade().unwrap().changed();
    }
    fn lifecycle(&self) -> &StdMutex<()> {
        &self.lifecycle
    }
    fn available(&self) -> bool {
        true
    }
    fn live(&self, _: Uuid, _: Uuid) -> bool {
        false
    }
    fn ready_to_resume(&self, _: Uuid) -> bool {
        false
    }
    fn question(&self, _: &LaunchGrant, _: &Session, _: Run) -> Option<Approval> {
        None
    }
    fn answer(&self, _: &Session, _: bool) -> bool {
        unreachable!()
    }
    fn runs(&self) -> Vec<Run> {
        Vec::new()
    }
    fn link_attach(&self, _: Attach<'_>) -> Result<Box<dyn Terminal>, Error> {
        unreachable!()
    }
    fn start(&self, _: Uuid, _: Uuid, _: AgentLaunch) -> bool {
        unreachable!()
    }
    fn stop(&self, _: Uuid) -> bool {
        unreachable!()
    }
}

struct Desktop {
    delivery: Arc<Delivery>,
    links: DesktopLinks,
    machine: Machine,
    sessions: DesktopSessions,
    task: JoinHandle<()>,
    repo: Arc<SqliteWorkspaceRepository>,
    _root: tempfile::TempDir,
}

#[derive(Default)]
struct PauseCleanup {
    request: tokio::sync::Notify,
    paused: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

impl Desktop {
    async fn open(name: &'static str) -> Self {
        Self::launch(name, None).await
    }

    async fn launch(name: &'static str, pause: Option<Arc<PauseCleanup>>) -> Self {
        let machine = machine();
        let root = tempdir().unwrap();
        let (mut links, incoming) = DesktopLinks::start(
            root.path(),
            Identity::disposable().unwrap(),
            machine,
            name.to_owned(),
        )
        .await
        .unwrap();
        let path = root.path().join("workspace.sqlite");
        let repo = tokio::task::spawn_blocking(move || {
            let repo = SqliteWorkspaceRepository::open(path).unwrap();
            repo.ensure_seeded(&Workspace::new(name, "General"))
                .unwrap();
            repo.upsert_project(&Project::new(name, "fixture".into()))
                .unwrap();
            Arc::new(repo)
        })
        .await
        .unwrap();
        let host = Host::default();
        let notify = host.notify.clone();
        // Disposable application secret, independent of the device identity.
        let mut secret = [0; 32];
        for chunk in secret.chunks_exact_mut(16) {
            chunk.copy_from_slice(Uuid::new_v4().as_bytes());
        }
        let control = OwnerControl::new(LaunchGrant::new(&secret), repo.clone(), host);
        let delivery = Arc::new(Delivery::default());
        let control = ObservedControl(control, delivery.clone());
        let owner = Owner::new(machine.id, repo.clone(), Arc::new(control), None);
        notify.set(Arc::downgrade(&owner)).unwrap();
        let (sessions, service) = DesktopSessions::bind(links.node(), owner, incoming);
        links.sessions = Some(sessions.clone());
        let task = tokio::spawn(async move {
            let Some(pause) = pause else {
                return service.await;
            };
            tokio::pin!(service);
            tokio::select! {
                _ = &mut service => return,
                _ = pause.request.notified() => pause.paused.notify_one(),
            }
            pause.resume.notified().await;
            service.await;
        });
        Self {
            delivery,
            links,
            machine,
            sessions,
            task,
            repo,
            _root: root,
        }
    }

    async fn viewer(&mut self, id: PairingId) -> Arc<Viewer> {
        loop {
            if let Some(viewer) = self.sessions.viewer(id) {
                return viewer;
            }
            assert!(self.sessions.changed().await);
        }
    }

    async fn close(self) {
        self.links.node().shutdown().await.unwrap();
        self.task.await.unwrap();
    }
}

async fn observed(viewer: &Viewer, matches: impl Fn(&Viewing) -> bool) -> Viewing {
    let mut changes = viewer.status();
    loop {
        let view = viewer.view();
        if matches(&view) {
            return view;
        }
        changes.changed().await.unwrap();
    }
}

#[test]
fn i1_i6_i11_desktop_sessions_keep_receipts_across_reconnect_and_retire_on_remove() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    runtime.block_on(async {
        let task = runtime.spawn(exercise());
        timeout(Duration::from_secs(35), task)
            .await
            .expect("desktop session deadline")
            .unwrap();
    });
}

async fn exercise() {
    let mut a = Desktop::open("A").await;
    let mut b = Desktop::open("B").await;
    let id = authorize(&a.links, &b.links).await;
    let va = a.viewer(id).await;
    let vb = b.viewer(id).await;
    let initial = observed(&va, |v| v.workspace.is_some())
        .await
        .workspace
        .unwrap();
    let reverse = observed(&vb, |v| v.workspace.is_some())
        .await
        .workspace
        .unwrap();
    assert_eq!(initial.machine_id, b.machine.id);
    assert_eq!(reverse.machine_id, a.machine.id);
    assert_eq!(initial.projects[0].name, "B");
    assert_eq!(a.sessions.display_name(id).as_deref(), Some("B"));
    assert_eq!(b.sessions.display_name(id).as_deref(), Some("A"));
    let old = va.session().unwrap();
    let command = Command {
        owner: b.machine.id,
        connection: old.connection(),
        operation_id: Uuid::new_v4(),
        action: reverie_peer::Action::CreateTopic {
            project_id: initial.projects[0].id,
            title: "Shared task".into(),
        },
    };
    let pairing = Uuid::from_bytes(*id.as_bytes());
    let key = PeerKey {
        grant: pairing,
        viewer: a.machine.id,
        operation: command.operation_id,
    };
    let (release, pause) = std::sync::mpsc::channel();
    *b.delivery.pause.lock().unwrap() = Some(pause);
    a.links.command(command.clone()).unwrap();
    b.delivery.committed.notified().await;
    old.disconnect();
    assert!(
        va.view()
            .operation
            .is_some_and(|r| r.status == Status::Pending)
    );
    release.send(()).unwrap();
    let result = observed(&va, |view| {
        view.operation
            .as_ref()
            .is_some_and(|r| r.operation_id == key.operation && r.status == Status::TopicCreated)
            && view
                .workspace
                .as_ref()
                .is_some_and(|w| w.topics.iter().any(|t| t.title == "Shared task"))
    })
    .await;
    let repo = b.repo.clone();
    let record = tokio::task::spawn_blocking(move || repo.peer_record(&key).unwrap().unwrap())
        .await
        .unwrap();
    assert_eq!(record.status, PeerStatus::TopicCreated);
    assert_eq!(result.operation.unwrap().topic_id, Some(record.subject));
    let replaced = observed(&va, |view| {
        view.workspace
            .as_ref()
            .and_then(|w| w.control.as_ref())
            .is_some_and(|control| control.connection != old.connection())
    })
    .await;
    assert!(Arc::ptr_eq(&va, &a.viewer(id).await));
    assert_eq!(a.sessions.display_name(id).as_deref(), Some("B"));
    assert_eq!(b.sessions.display_name(id).as_deref(), Some("A"));
    assert_eq!(
        *b.delivery.calls.lock().unwrap(),
        [(key.operation, true), (key.operation, false)]
    );
    let receipt = replaced.operation.unwrap();
    assert_eq!(receipt.operation_id, key.operation);
    assert!(receipt.status == Status::TopicCreated);
    assert_eq!(receipt.topic_id, Some(record.subject));
    assert!(va.enqueue(command).is_err());
    assert_eq!(
        replaced
            .workspace
            .unwrap()
            .topics
            .iter()
            .filter(|t| t.title == "Shared task")
            .count(),
        1
    );
    assert!(matches!(
        a.links.perform(Action::Remove { pairing }).await.unwrap(),
        Reply::Removed {
            durable: "committed",
            cleanup_complete: true,
            ..
        }
    ));
    assert!(a.sessions.viewer(id).is_none());
    assert!(a.sessions.display_name(id).is_none());
    assert!(va.view().workspace.is_none());
    assert!(va.view().operation.is_none());
    let repo = b.repo.clone();
    assert_eq!(
        tokio::task::spawn_blocking(move || repo.peer_record(&key).unwrap())
            .await
            .unwrap(),
        Some(record)
    );
    observed(&vb, |view| view.workspace.is_none()).await;
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn dropping_registry_clears_the_view_even_with_a_retained_session() {
    timeout(Duration::from_secs(18), async {
        let mut a = Desktop::open("A").await;
        let b = Desktop::open("B").await;
        let id = authorize(&a.links, &b.links).await;
        let viewer = a.viewer(id).await;
        let view = observed(&viewer, |v| v.workspace.is_some()).await;
        let retained = viewer.session().unwrap();
        a.links.sessions = None;
        drop(a.sessions);
        a.task.await.unwrap();
        observed(&viewer, |v| v.workspace.is_none()).await;
        assert!(viewer.session().is_none());
        assert!(
            viewer
                .enqueue(Command {
                    owner: b.machine.id,
                    connection: retained.connection(),
                    operation_id: Uuid::new_v4(),
                    action: reverie_peer::Action::CreateTopic {
                        project_id: view.workspace.unwrap().projects[0].id,
                        title: "Retired".into(),
                    }
                })
                .is_err()
        );
        // Closing the last receiver already stops the node.
        a.links.node().shutdown().await.unwrap();
        b.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn i6_removal_does_not_report_cleanup_until_the_desktop_catches_up() {
    for failed in [false, true] {
        timeout(Duration::from_secs(22), async {
            let pause = Arc::new(PauseCleanup::default());
            let mut a = Desktop::launch("A", Some(pause.clone())).await;
            let b = Desktop::open("B").await;
            let id = authorize(&a.links, &b.links).await;
            let viewer = a.viewer(id).await;
            observed(&viewer, |v| v.workspace.is_some()).await;
            let retained = viewer.session().unwrap();
            pause.request.notify_one();
            pause.paused.notified().await;
            if failed {
                std::fs::create_dir(a._root.path().join(store::STAGED)).unwrap();
            } else {
                // The registry still owes cleanup for this offline grant.
                retained.disconnect();
            }
            let pairing = Uuid::from_bytes(*id.as_bytes());
            let Reply::Removed {
                durable,
                suspended,
                cleanup_complete,
            } = a.links.perform(Action::Remove { pairing }).await.unwrap()
            else {
                panic!()
            };
            assert!(!cleanup_complete);
            assert_eq!(suspended, failed);
            assert_eq!(durable, if failed { "failed" } else { "committed" });
            assert!(a.sessions.viewer(id).is_none());
            pause.resume.notify_one();
            assert!(a.sessions.wait_removed(id).await);
            assert!(viewer.view().workspace.is_none());
            tokio::join!(a.close(), b.close());
        })
        .await
        .unwrap();
    }
}
