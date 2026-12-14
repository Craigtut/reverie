use super::*;
use crate::{
    InMemoryWorkspaceRepository, Project, Workspace, WorkspaceRepository, WorkspaceSnapshot,
    peer::{Controller, Permit},
};
use reverie_peer::{Action, Command, Control, Receipt, Status, Viewer, Viewing};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

#[derive(Default)]
pub(super) struct Recorder {
    pause: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            std::sync::mpsc::Receiver<()>,
        )>,
    >,
    accepted: AtomicUsize,
    last: Mutex<Option<Uuid>>,
    lookups: Mutex<Vec<(Uuid, Uuid)>>,
    unavailable: AtomicBool,
}

impl Controller for Recorder {
    fn describe(&self, connection: Uuid, _: &WorkspaceSnapshot) -> Control {
        Control {
            connection,
            targets: vec![],
            runs: vec![],
            resumes: vec![],
            unavailable: self
                .unavailable
                .load(SeqCst)
                .then(|| reverie_peer::Unavailable {
                    topic_id: None,
                    session_id: None,
                    reason: "Awaiting local confirmation".into(),
                })
                .into_iter()
                .collect(),
            approvals: vec![],
        }
    }
    fn handle(&self, permit: Permit<'_>, op: Uuid, action: Option<Action>) -> Receipt {
        let ok = if action.is_some() {
            permit
                .reserve(|| {
                    self.accepted.fetch_add(1, SeqCst);
                    let pause = self.pause.lock().unwrap().take();
                    if let Some((signal, resume)) = pause {
                        signal.send(()).unwrap();
                        resume.recv_timeout(Duration::from_secs(16)).unwrap();
                    }
                    *self.last.lock().unwrap() = Some(op);
                })
                .is_some()
        } else {
            let connection = Uuid::from_bytes(*permit.context.connection().as_bytes());
            self.lookups.lock().unwrap().push((connection, op));
            *self.last.lock().unwrap() == Some(op)
        };
        Receipt {
            operation_id: op,
            status: if ok {
                Status::TopicCreated
            } else {
                Status::Unknown
            },
            topic_id: None,
            session_id: None,
            terminal_id: None,
            message: None,
        }
    }
}

pub(super) fn host(
    id: Uuid,
    controller: Arc<dyn Controller>,
    bridge: Option<Arc<crate::ConnectionService>>,
) -> Arc<Owner> {
    let repo = Arc::new(InMemoryWorkspaceRepository::new());
    repo.ensure_seeded(&Workspace::new("test", "General"))
        .unwrap();
    repo.upsert_project(&Project::new("visible", "fixture".into()))
        .unwrap();
    Owner::new(id, repo, controller, bridge)
}

pub(super) async fn wait(viewer: &Viewer, check: impl Fn(&Viewing) -> bool) -> Viewing {
    let mut status = viewer.status();
    timeout(Duration::from_secs(6), async {
        loop {
            let view = viewer.view();
            if check(&view) {
                return view;
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("missing viewer update")
}

#[tokio::test]
async fn i1_i10_phone_receives_projection_and_receipt_without_an_agent_stream() {
    let (a, b, left, right) = pair(DeviceKind::Phone).await;
    let recorder = Arc::new(Recorder::default());
    let owner = host(b.machine.id, recorder.clone(), None);
    let viewer = Viewer::new(left.context().pairing(), left.context().peer());
    assert!(left.open(device_link::Kind::Agents).await.is_err());
    let client = viewer.connect(Arc::new(left)).unwrap();
    let id = client.connection();
    let service = tokio::spawn(owner.serve(Arc::new(right), None, "Phone".into()));
    let driver = tokio::spawn(async move { client.run_phone().await });
    let view = wait(&viewer, |v| v.workspace.is_some())
        .await
        .workspace
        .unwrap();
    assert_eq!(view.machine_id, b.machine.id);
    assert_eq!(view.projects[0].name, "visible");
    let op = Uuid::new_v4();
    viewer
        .enqueue(Command {
            owner: b.machine.id,
            connection: id,
            operation_id: op,
            action: Action::CreateTopic {
                project_id: view.projects[0].id,
                title: "demo".into(),
            },
        })
        .unwrap();
    wait(&viewer, |v| {
        v.operation
            .as_ref()
            .is_some_and(|r| r.operation_id == op && r.status == Status::TopicCreated)
    })
    .await;
    assert_eq!(recorder.accepted.load(SeqCst), 1);
    b.node.shutdown().await.unwrap();
    a.node.shutdown().await.unwrap();
    let _ = driver.await.unwrap();
    let _ = service.await.unwrap();
    assert!(viewer.view().workspace.is_none());
}

#[tokio::test]
async fn control_changes_push_a_new_projection_without_a_workspace_commit() {
    let (a, b, left, right) = pair(DeviceKind::Phone).await;
    let recorder = Arc::new(Recorder::default());
    let owner = host(b.machine.id, recorder.clone(), None);
    let viewer = Viewer::new(left.context().pairing(), left.context().peer());
    let client = viewer.connect(Arc::new(left)).unwrap();
    let service = tokio::spawn(owner.clone().serve(Arc::new(right), None, "Phone".into()));
    let driver = tokio::spawn(async move { client.run_phone().await });
    let initial = wait(&viewer, |v| v.workspace.is_some())
        .await
        .workspace
        .unwrap();
    assert!(initial.control.as_ref().unwrap().unavailable.is_empty());
    // The reconciliation timer runs every three seconds. Require the push
    // before its next tick and never touch the workspace repository.
    for blocked in [true, false] {
        recorder.unavailable.store(blocked, SeqCst);
        owner.changed();
        let updated = timeout(
            Duration::from_secs(2),
            wait(&viewer, |v| {
                v.workspace
                    .as_ref()
                    .and_then(|w| w.control.as_ref())
                    .is_some_and(|c| c.unavailable.len() == usize::from(blocked))
            }),
        )
        .await
        .expect("control change was not pushed");
        assert_eq!(
            updated.workspace.unwrap().projects[0].id,
            initial.projects[0].id
        );
    }
    assert_eq!(recorder.accepted.load(SeqCst), 0);
    b.node.shutdown().await.unwrap();
    a.node.shutdown().await.unwrap();
    let _ = driver.await.unwrap();
    let _ = service.await.unwrap();
}

#[tokio::test]
async fn i6_decision_and_commit_check_authority_after_preparation() {
    let (a, b, _left, right) = pair(DeviceKind::Desktop).await;
    let context = right.context();
    let permit = Permit {
        grant: Uuid::from_bytes(*context.pairing().as_bytes()),
        viewer: a.machine.id,
        context: &context,
    };
    let commits = AtomicUsize::new(0);
    let prepared = || commits.fetch_add(1, SeqCst);
    assert_eq!(permit.reserve(prepared), Some(0));
    b.node.remove(context.pairing()).await.unwrap();
    assert_eq!(permit.reserve(prepared), None);
    assert_eq!(commits.load(SeqCst), 1);
    a.node.shutdown().await.unwrap();
    b.node.shutdown().await.unwrap();
}

#[tokio::test]
async fn i11_reset_mid_command_looks_up_the_original_without_replay() {
    let (mut a, mut b, mut left, right) = pair(DeviceKind::Phone).await;
    let prefix = left.reset_control_after_prefix().unwrap();
    let recorder = Arc::new(Recorder::default());
    let owner = host(b.machine.id, recorder.clone(), None);
    let viewer = Viewer::new(left.context().pairing(), left.context().peer());
    let first = viewer.connect(Arc::new(left)).unwrap();
    let connection = first.connection();
    let service = tokio::spawn(owner.clone().serve(Arc::new(right), None, "Phone".into()));
    let driver = tokio::spawn(async move { first.run_phone().await });
    let workspace = wait(&viewer, |v| v.workspace.is_some())
        .await
        .workspace
        .unwrap();
    let op = Uuid::new_v4();
    viewer
        .enqueue(Command {
            owner: b.machine.id,
            connection,
            operation_id: op,
            action: Action::CreateTopic {
                project_id: workspace.projects[0].id,
                title: "interrupted".into(),
            },
        })
        .unwrap();

    timeout(Duration::from_secs(6), async {
        prefix.await.unwrap();
        assert!(driver.await.unwrap().is_err());
        assert!(service.await.unwrap().is_err());
    })
    .await
    .expect("control reset did not disconnect both sides");
    let offline = viewer.view();
    assert!(offline.phase == reverie_peer::Phase::Offline);
    assert!(offline.workspace.is_none());
    let uncertain = offline.operation.unwrap();
    assert_eq!(uncertain.operation_id, op);
    assert!(uncertain.status == Status::Pending);
    assert_eq!(recorder.accepted.load(SeqCst), 0);
    assert!(recorder.lookups.lock().unwrap().is_empty());

    let (left, right) = timeout(Duration::from_secs(12), async {
        tokio::join!(a.links.recv(), b.links.recv())
    })
    .await
    .unwrap();
    let client = viewer.connect(Arc::new(left.unwrap())).unwrap();
    let replacement = client.connection();
    assert_ne!(replacement, connection);
    let service = tokio::spawn(owner.serve(Arc::new(right.unwrap()), None, "Phone".into()));
    let driver = tokio::spawn(async move { client.run_phone().await });
    wait(&viewer, |v| {
        v.operation
            .as_ref()
            .is_some_and(|r| r.operation_id == op && r.status == Status::Unknown)
    })
    .await;
    b.node.shutdown().await.unwrap();
    a.node.shutdown().await.unwrap();
    let _ = driver.await.unwrap();
    let _ = service.await.unwrap();
    assert_eq!(*recorder.lookups.lock().unwrap(), [(replacement, op)]);
    assert_eq!(recorder.accepted.load(SeqCst), 0);
}

#[tokio::test]
async fn i11_lost_receipt_on_new_connection_queries_the_original_without_replay() {
    let (mut a, mut b, left, right) = pair(DeviceKind::Phone).await;
    let recorder = Arc::new(Recorder::default());
    let (signal, committed) = tokio::sync::oneshot::channel();
    let (resume, wait_for_release) = std::sync::mpsc::channel();
    *recorder.pause.lock().unwrap() = Some((signal, wait_for_release));
    let owner = host(b.machine.id, recorder.clone(), None);
    let viewer = Viewer::new(left.context().pairing(), left.context().peer());
    let first = viewer.connect(Arc::new(left)).unwrap();
    let id = first.connection();
    let service = tokio::spawn(owner.clone().serve(Arc::new(right), None, "Phone".into()));
    let driver = tokio::spawn(async move { first.run_phone().await });
    let view = wait(&viewer, |v| v.workspace.is_some())
        .await
        .workspace
        .unwrap();
    let op = Uuid::new_v4();
    viewer
        .enqueue(Command {
            owner: b.machine.id,
            connection: id,
            operation_id: op,
            action: Action::CreateTopic {
                project_id: view.projects[0].id,
                title: "demo".into(),
            },
        })
        .unwrap();
    timeout(Duration::from_secs(5), committed)
        .await
        .unwrap()
        .unwrap();
    service.abort();
    assert!(service.await.unwrap_err().is_cancelled());
    let _ = timeout(Duration::from_secs(6), driver)
        .await
        .unwrap()
        .unwrap();
    let status = viewer.view().operation.unwrap();
    assert!(status.operation_id == op && status.status == Status::Pending);
    let (left, right) = timeout(Duration::from_secs(12), async {
        tokio::join!(a.links.recv(), b.links.recv())
    })
    .await
    .unwrap();
    let client = viewer.connect(Arc::new(left.unwrap())).unwrap();
    let replacement = client.connection();
    assert_ne!(replacement, id);
    let mut attempts = owner.changes.subscribe();
    let service = tokio::spawn(owner.serve(Arc::new(right.unwrap()), None, "Phone".into()));
    let driver = tokio::spawn(async move { client.run_phone().await });
    // The replacement made a lookup while the accepted mutation had no
    // record. Pending must cause another lookup, never another mutation.
    timeout(Duration::from_secs(4), async {
        attempts.changed().await.unwrap();
        attempts.changed().await.unwrap();
    })
    .await
    .unwrap();
    assert!(recorder.lookups.lock().unwrap().is_empty());
    assert!(recorder.last.lock().unwrap().is_none());
    resume.send(()).unwrap();
    wait(&viewer, |v| {
        v.operation
            .as_ref()
            .is_some_and(|r| r.operation_id == op && r.status == Status::TopicCreated)
    })
    .await;
    assert_eq!(recorder.accepted.load(SeqCst), 1);
    assert_eq!(*recorder.lookups.lock().unwrap(), [(replacement, op)]);
    b.node.shutdown().await.unwrap();
    a.node.shutdown().await.unwrap();
    let _ = driver.await.unwrap();
    let _ = service.await.unwrap();
}

#[tokio::test]
async fn i10_receipt_arrives_while_a_large_projection_is_blocked() {
    use reverie_peer::link::{self, Kind, Request};
    let (a, b, left, right) = pair(DeviceKind::Phone).await;
    let mut projection = right.open(Kind::Projection).await.unwrap();
    let stalled = left.accept().await.unwrap();
    assert_eq!(stalled.kind(), Kind::Projection);
    let mut bulk = tokio::spawn(async move { projection.write(&vec![0; 2 * 1024 * 1024]).await });
    assert!(
        timeout(Duration::from_millis(100), &mut bulk)
            .await
            .is_err()
    );
    let mut control = left.open(Kind::Control).await.unwrap();
    let receiving = right.accept().await.unwrap();
    let owner = host(b.machine.id, Arc::new(Recorder::default()), None);
    let task = tokio::spawn(owner.control(receiving, a.machine.id, right.context()));
    let operation_id = Uuid::new_v4();
    let request = Request::GetOperation {
        owner: b.machine.id,
        connection: Uuid::from_bytes(*left.id().as_bytes()),
        operation_id,
    };
    control
        .write(&link::command(&request).unwrap())
        .await
        .unwrap();
    let reply = timeout(Duration::from_secs(3), control.read(link::CONTROL_BYTES))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        link::read_receipt(reply.bytes()).unwrap().operation_id,
        operation_id
    );
    assert!(!bulk.is_finished());
    drop(stalled);
    let _ = bulk.await;
    b.node.shutdown().await.unwrap();
    a.node.shutdown().await.unwrap();
    let _ = task.await.unwrap();
}
