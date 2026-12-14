use super::*;
use crate::{
    WorkspaceSnapshot,
    peer::{Controller, Permit, Terminal},
};
use device_link::{Delivery, Error};
use reverie_peer::{
    Action, Control, Receipt, Run, Viewer, link::Operation, terminal::TerminalAction,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use tokio::sync::{Notify, oneshot};

struct Pause {
    here: oneshot::Sender<()>,
    resume: std::sync::mpsc::Receiver<()>,
}
#[derive(Default)]
struct Screen {
    active: AtomicBool,
    attach: Mutex<Option<Pause>>,
    lease: Mutex<Option<super::super::AttachmentLease>>,
    claims: AtomicUsize,
    finished: Notify,
    count: AtomicUsize,
    before: Mutex<Option<Pause>>,
    after: Mutex<Option<Pause>>,
    history: Mutex<Option<Pause>>,
    wake: Mutex<Option<Arc<Notify>>>,
}
impl Screen {
    fn stop(point: &Mutex<Option<Pause>>) {
        if let Some(pause) = point.lock().unwrap().take() {
            pause.here.send(()).unwrap();
            pause.resume.recv_timeout(Duration::from_secs(12)).unwrap();
        }
    }
    fn pause(point: &Mutex<Option<Pause>>) -> (oneshot::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (here, wait) = oneshot::channel();
        let (go, resume) = std::sync::mpsc::channel();
        *point.lock().unwrap() = Some(Pause { here, resume });
        (wait, go)
    }
    fn changed(&self) {
        self.wake.lock().unwrap().as_ref().unwrap().notify_one();
    }
}

fn frame(generation: u8, dirty: u8) -> Vec<u8> {
    let mut bytes = vec![1, generation, 0, 0, 0, dirty, 80, 0, 24, 0];
    bytes.resize(51, 0);
    bytes[34] = 24;
    bytes
}

struct Display(Arc<Screen>);
struct Lease {
    screen: Arc<Screen>,
    generation: u8,
    frames: Vec<Vec<u8>>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.screen.active.store(false, SeqCst);
    }
}
impl Controller for Display {
    fn describe(&self, connection: Uuid, _: &WorkspaceSnapshot) -> Control {
        Control {
            connection,
            targets: vec![],
            runs: vec![],
            resumes: vec![],
            unavailable: vec![],
            approvals: vec![],
        }
    }
    fn handle(&self, _: Permit<'_>, _: Uuid, _: Option<Action>) -> Receipt {
        unreachable!()
    }
    fn link_attach(&self, request: super::super::Attach<'_>) -> Result<Box<dyn Terminal>, Error> {
        Screen::stop(&self.0.attach);
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let result = request.permit.accept(&tx, ());
        if let Err(error) = result {
            self.0.finished.notify_one();
            return Err(error);
        }
        rx.try_recv().unwrap();
        self.0.claims.fetch_add(1, SeqCst);
        self.0.finished.notify_one();
        *self.0.wake.lock().unwrap() = Some(request.frames);
        *self.0.lease.lock().unwrap() = Some(request.lease);
        if self.0.active.swap(true, SeqCst) {
            return Err(Error::Deferred);
        }
        Ok(Box::new(Lease {
            screen: self.0.clone(),
            generation: 1,
            frames: vec![frame(1, 2)],
        }))
    }
}

impl Terminal for Lease {
    fn link_accept(
        &mut self,
        generation: u32,
        action: TerminalAction,
        queue: &super::super::TerminalPermit<'_>,
    ) -> Result<super::super::HostReply, Error> {
        if !self.screen.active.load(SeqCst) || generation != self.generation as u32 {
            return Err(Error::Retired);
        }
        Screen::stop(&self.screen.before);
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        queue.accept(&sender, action)?;
        Screen::stop(&self.screen.after);
        let accepted = receiver.try_recv().unwrap();
        let result = self.apply(accepted);
        let screen = self.screen.clone();
        Ok(Box::new(move || {
            if result.is_some() {
                Screen::stop(&screen.history);
            }
            Ok(result)
        }))
    }
    fn drain(&mut self) -> anyhow::Result<Vec<Vec<u8>>> {
        anyhow::ensure!(self.screen.active.load(SeqCst), "inactive");
        Ok(std::mem::take(&mut self.frames))
    }
}

impl Lease {
    fn apply(&mut self, action: TerminalAction) -> Option<Vec<u8>> {
        match action {
            TerminalAction::History {
                start_id,
                generation,
                count,
            } => {
                let mut band = vec![2];
                band.extend_from_slice(&generation.to_le_bytes());
                band.extend_from_slice(&start_id.to_le_bytes());
                band.extend_from_slice(&count.to_le_bytes());
                for _ in 0..count {
                    band.extend_from_slice(&80u16.to_le_bytes());
                    for col in 0u16..80 {
                        band.extend_from_slice(&col.to_le_bytes());
                        band.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0]);
                    }
                }
                return Some(band);
            }
            TerminalAction::Resize { .. } => {
                self.generation += 1;
                self.frames.push(frame(self.generation, 2));
            }
            TerminalAction::Input { .. } | TerminalAction::Paste { .. } => {
                self.screen.count.fetch_add(1, SeqCst);
                self.frames.push(frame(self.generation, 1));
            }
        }
        self.screen.changed();
        None
    }
}
async fn run(
    case: impl AsyncFnOnce(
        &Screen,
        &PairedNode,
        device_link::PairingId,
        &mut reverie_peer::Input,
        &mut reverie_peer::Frames,
    ),
) {
    timeout(Duration::from_secs(16), async {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let screen = Arc::new(Screen::default());
        let owner = control::host(b.machine.id, Arc::new(Display(screen.clone())), None);
        let id = left.context().pairing();
        let viewer = Viewer::new(id, left.context().peer());
        let client = viewer.connect(Arc::new(left)).unwrap();
        let service = tokio::spawn(owner.serve(Arc::new(right), None, "Phone".into()));
        let driver = tokio::spawn({
            let client = client.clone();
            async move { client.run_phone().await }
        });
        control::wait(&viewer, |v| v.workspace.is_some()).await;
        let run = Run {
            session_id: Uuid::new_v4(),
            terminal_id: Uuid::new_v4(),
        };
        let (mut input, mut frames) = client.attach(run, 80, 24).await.unwrap();
        assert_eq!(frames.next().await.unwrap().bytes(), frame(1, 2));
        assert!(matches!(
            input.send(Operation::Input, "1").await,
            Err(Delivery::Unsent(_))
        ));
        input.applied(1).await.unwrap();
        input.send(Operation::Input, "1").await.unwrap();
        assert_eq!(frames.next().await.unwrap().bytes()[5], 1);
        assert_eq!(screen.count.load(SeqCst), 1);
        case(&screen, &b.node, id, &mut input, &mut frames).await;
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
        let _ = driver.await.unwrap();
        let _ = service.await.unwrap();
    })
    .await
    .expect("terminal deadline");
}

#[tokio::test]
async fn i6_i11_terminal_removal_before_and_after_queue_insertion() {
    for before in [true, false] {
        run(async |screen, node, id, input, _| {
            let (pause, resume) = Screen::pause(if before {
                &screen.before
            } else {
                &screen.after
            });
            input.send(Operation::Input, "2").await.unwrap();
            pause.await.unwrap();
            let removal = node.remove(id).await.unwrap();
            assert_eq!(removal.durable, Outcome::Committed);
            resume.send(()).unwrap();
            while screen.active.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert_eq!(screen.count.load(SeqCst), if before { 1 } else { 2 });
        })
        .await;
    }
}

#[tokio::test]
async fn i10_i11_resize_fences_input_and_a_late_history_band() {
    run(async |screen, _, _, input, frames| {
        let history = input.history();
        let rows = history.rows(0, 100).await.unwrap();
        assert_eq!(rows.bytes().len(), 72_217);
        let (pause, resume) = Screen::pause(&screen.after);
        let outstanding = tokio::spawn(async move { history.rows(0, 100).await });
        pause.await.unwrap();
        input
            .send(
                Operation::Resize {
                    cols: 120,
                    rows: 32,
                },
                "",
            )
            .await
            .unwrap();
        resume.send(()).unwrap();
        assert!(outstanding.await.unwrap().is_err());
        assert!(input.send(Operation::Input, "2").await.is_err());
        assert_eq!(frames.next().await.unwrap().bytes()[1], 2);
        assert!(input.applied(1).await.is_err());
        input.applied(2).await.unwrap();
        input.send(Operation::Paste, "3").await.unwrap();
        assert_eq!(frames.next().await.unwrap().bytes()[5], 1);
        assert_eq!(screen.count.load(SeqCst), 2);
        screen.active.store(false, SeqCst);
        screen.changed();
        assert!(frames.next().await.is_err());
    })
    .await;
}

#[tokio::test]
async fn i6_idle_viewer_expires_while_the_link_is_healthy() {
    run(async |screen, node, _, _, frames| {
        assert!(frames.next().await.is_err());
        assert!(!screen.active.load(SeqCst));
        assert_eq!(node.status().snapshot().connected, 1);
    })
    .await;
}

#[tokio::test]
async fn i6_i10_desktop_views_work_both_ways_and_suspension_only_drops_outgoing_control() {
    timeout(Duration::from_secs(12), async {
        let (a, b, left, right) = pair(DeviceKind::Desktop).await;
        let x = Arc::new(Screen::default());
        let y = Arc::new(Screen::default());
        let start = |node: &Node, link: Link, screen: Arc<Screen>| {
            let owner = control::host(node.machine.id, Arc::new(Display(screen)), None);
            let viewer = Viewer::new(link.context().pairing(), link.context().peer());
            let service =
                tokio::spawn(owner.serve(Arc::new(link), Some(viewer.clone()), "Desktop".into()));
            (viewer, service)
        };
        let (va, ta) = start(&a, left, x.clone());
        let (vb, tb) = start(&b, right, y.clone());
        let mut live = Vec::new();
        for viewer in [&va, &vb] {
            control::wait(viewer, |v| v.workspace.is_some()).await;
            let session = viewer.session().unwrap();
            let run = Run {
                session_id: Uuid::new_v4(),
                terminal_id: Uuid::new_v4(),
            };
            let (mut input, mut output) = session.attach(run, 80, 24).await.unwrap();
            assert_eq!(output.next().await.unwrap().bytes()[5], 2);
            input.applied(1).await.unwrap();
            input.send(Operation::Input, "1").await.unwrap();
            assert_eq!(output.next().await.unwrap().bytes()[5], 1);
            live.push((input, output));
        }
        let queued = va.session().unwrap().attach(
            Run {
                session_id: Uuid::new_v4(),
                terminal_id: Uuid::new_v4(),
            },
            80,
            24,
        );
        va.suspend();
        assert!(matches!(queued.await, Err(Error::Retired)));
        assert_eq!(y.claims.load(SeqCst), 1);
        timeout(Duration::from_secs(2), async {
            while y.active.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("suspension must release without another viewer call");
        assert!(live[0].0.send(Operation::Input, "2").await.is_err());
        assert!(live[0].1.next().await.is_err());
        live[1].0.send(Operation::Input, "2").await.unwrap();
        assert_eq!(live[1].1.next().await.unwrap().bytes()[5], 1);
        assert_eq!(x.count.load(SeqCst), 2);
        assert_eq!(y.count.load(SeqCst), 1);
        drop(live);
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
        let _ = ta.await.unwrap();
        let _ = tb.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn withheld_history_does_not_block_input_renewal_or_expiry() {
    run(async |screen, _, _, input, frames| {
        let (paused, resume) = Screen::pause(&screen.history);
        let history = input.history();
        let rows = tokio::spawn(async move { history.rows(0, 100).await });
        paused.await.unwrap();
        input.send(Operation::Input, "2").await.unwrap();
        assert_eq!(
            timeout(Duration::from_secs(1), frames.next())
                .await
                .unwrap()
                .unwrap()
                .bytes()[5],
            1
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
        input.send(Operation::Renew, "").await.unwrap();
        let start = std::time::Instant::now();
        assert!(frames.next().await.is_err());
        assert!(start.elapsed() >= Duration::from_millis(5700));
        assert!(!screen.active.load(SeqCst));
        resume.send(()).unwrap();
        assert!(rows.await.unwrap().is_err());
    })
    .await;
}

#[tokio::test]
async fn takeover_closes_retained_history_and_input() {
    run(async |screen, _, _, input, frames| {
        let (paused, resume) = Screen::pause(&screen.history);
        let history = input.history();
        let rows = tokio::spawn(async move { history.rows(0, 100).await });
        paused.await.unwrap();
        // Reclaim the host before the frame pump can observe the takeover.
        screen.lease.lock().unwrap().as_ref().unwrap().retire();
        resume.send(()).unwrap();
        assert!(rows.await.unwrap().is_err());
        screen.active.store(false, SeqCst);
        screen.changed();
        assert!(frames.next().await.is_err());
        assert!(matches!(
            input.send(Operation::Input, "late").await,
            Err(Delivery::Unsent(Error::Retired))
        ));
        assert!(matches!(
            input.history().rows(0, 1).await,
            Err(Error::Retired)
        ));
    })
    .await;
}

#[tokio::test]
async fn delayed_attach_cannot_claim_after_release_expiry_or_removal() {
    for stop in ["reset", "release", "timeout", "remove"] {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let screen = Arc::new(Screen::default());
        let (paused, resume) = Screen::pause(&screen.attach);
        let id = left.context().pairing();
        let viewer = Viewer::new(id, left.context().peer());
        let client = viewer.connect(Arc::new(left)).unwrap();
        let run = Run {
            session_id: Uuid::new_v4(),
            terminal_id: Uuid::new_v4(),
        };
        let (mut input, _frames) = client.attach(run, 80, 24).await.unwrap();
        let terminal = right.accept().await.unwrap();
        let service = tokio::spawn(super::super::terminal::Screens::default().open(
            terminal,
            b.machine.id,
            right.context(),
            Arc::new(Display(screen.clone())),
        ));
        timeout(Duration::from_secs(4), paused)
            .await
            .unwrap()
            .unwrap();
        match stop {
            "reset" => drop(input),
            "release" => input.send(Operation::Release, "").await.unwrap(),
            "remove" => {
                b.node.remove(id).await.unwrap();
            }
            _ => {
                input.send(Operation::Renew, "").await.unwrap();
            }
        }
        // Observe cancellation on the owner. Dropping Input invalidates the
        // viewer's shared grid before the reset has reached the owner.
        let result = timeout(Duration::from_secs(8), service)
            .await
            .unwrap()
            .unwrap();
        if stop == "timeout" {
            assert!(matches!(result, Err(Error::Timeout)));
        }
        resume.send(()).unwrap();
        timeout(Duration::from_secs(3), screen.finished.notified())
            .await
            .unwrap();
        assert_eq!(screen.claims.load(SeqCst), 0, "{stop}");
        assert!(!screen.active.load(SeqCst));
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
    }
}

mod parity;
