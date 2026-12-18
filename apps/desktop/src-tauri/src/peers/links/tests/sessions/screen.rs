//! Disposable terminal host. Exercise the same registry, frame window,
//! acknowledgements and binary history as the main-window commands.
use super::*;
use reverie_core::peer::link::{HostReply, TerminalPermit};
use reverie_link::terminal::{Action as Input, Target};
use reverie_peer::terminal::TerminalAction;
use tokio::sync::{Notify, mpsc};

pub(super) struct Screen {
    pub(super) run: Run,
    text: StdMutex<String>,
    local: StdMutex<bool>,
    released: Notify,
    lease: StdMutex<Option<reverie_core::peer::link::AttachmentLease>>,
}
struct View {
    screen: Arc<Screen>,
    wake: Arc<Notify>,
    generation: u8,
    cols: u8,
    frames: Vec<Vec<u8>>,
}
impl Drop for View {
    fn drop(&mut self) {
        self.screen.released.notify_one();
    }
}

fn accept<T>(permit: &TerminalPermit<'_>, value: T) -> Result<T, Error> {
    let (tx, mut rx) = mpsc::channel(1);
    permit.accept(&tx, value)?;
    Ok(rx.try_recv().unwrap())
}

impl Screen {
    pub(super) fn install(delivery: &Delivery) -> Arc<Self> {
        delivery
            .screen
            .get_or_init(|| {
                Arc::new(Self {
                    run: Run {
                        session_id: Uuid::new_v4(),
                        terminal_id: Uuid::new_v4(),
                    },
                    text: StdMutex::default(),
                    local: StdMutex::default(),
                    released: Notify::new(),
                    lease: StdMutex::default(),
                })
            })
            .clone()
    }

    pub(super) fn text(&self) -> String {
        self.text.lock().unwrap().clone()
    }

    pub(super) async fn wait_released(&self) {
        timeout(Duration::from_secs(5), self.released.notified())
            .await
            .expect("terminal lease not released");
    }

    pub(super) fn attach(
        self: &Arc<Self>,
        request: Attach<'_>,
    ) -> Result<Box<dyn Terminal>, Error> {
        assert!(request.run == self.run);
        let mut local = self.local.lock().unwrap();
        if *local && !request.take_control {
            return Err(Error::Refused);
        }
        accept(&request.permit, ())?;
        *local = false;
        *self.lease.lock().unwrap() = Some(request.lease);
        let mut view = View {
            screen: self.clone(),
            wake: request.frames,
            generation: 1,
            cols: request.cols as u8,
            frames: vec![],
        };
        view.frame(2);
        Ok(Box::new(view))
    }
}

impl View {
    fn frame(&mut self, dirty: u8) {
        let mut bytes = vec![1, self.generation, 0, 0, 0, dirty, self.cols, 0, 24, 0];
        bytes.resize(51, 0);
        bytes[34] = 24;
        self.frames.push(bytes);
        self.wake.notify_one();
    }
}

impl Terminal for View {
    fn link_accept(
        &mut self,
        generation: u32,
        action: TerminalAction,
        permit: &TerminalPermit<'_>,
    ) -> Result<HostReply, Error> {
        assert_eq!(generation, u32::from(self.generation));
        let result = match accept(permit, action)? {
            TerminalAction::Input { input: text } | TerminalAction::Paste { text } => {
                self.screen.text.lock().unwrap().push_str(&text);
                self.frame(1);
                None
            }
            TerminalAction::Resize { cols, .. } => {
                self.cols = cols as u8;
                self.generation += 1;
                self.frame(2);
                None
            }
            TerminalAction::History {
                start_id, count, ..
            } => {
                let mut band = vec![2];
                band.extend(generation.to_le_bytes());
                band.extend(start_id.to_le_bytes());
                band.extend(count.to_le_bytes());
                band.resize(17 + count as usize * 2, 0);
                Some(band)
            }
        };
        Ok(Box::new(move || Ok(result)))
    }
    fn drain(&mut self) -> anyhow::Result<Vec<Vec<u8>>> {
        Ok(std::mem::take(&mut self.frames))
    }
}

#[test]
fn i6_i9_i10_canvas_applies_before_input_and_releases_on_suspend_or_removal() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    runtime.block_on(async {
        timeout(Duration::from_secs(35), runtime.spawn(exercise_canvas()))
            .await
            .unwrap()
            .unwrap();
    });
}

async fn exercise_canvas() {
    let mut a = Desktop::open("A").await;
    let b = Desktop::open("B").await;
    let screen = Screen::install(&b.delivery);
    let run = screen.run;
    let id = authorize(&a.links, &b.links).await;
    let viewer = a.viewer(id).await;
    observed(&viewer, |v| v.workspace.is_some()).await;
    let pairing = Uuid::from_bytes(*id.as_bytes());
    let target = Target {
        viewer_epoch: 0,
        pairing,
        owner: b.machine.id,
        connection: viewer.session().unwrap().connection(),
        run,
        attachment: Uuid::new_v4(),
    };
    let projection = serde_json::to_value(a.links.snapshot(0, "A".into())).unwrap();
    let row = &projection["devices"][0];
    assert_eq!(row["id"], pairing.to_string());
    assert_eq!(row["workspace"]["machineId"], b.machine.id.to_string());
    assert_eq!(row["phase"], "online");
    assert_eq!(row["name"], "B");
    let connect = |target, take_control| {
        let (tx, rx) = mpsc::channel(2);
        a.links
            .open_terminal(target, 80, 24, take_control, move |frame| {
                tx.try_send(frame).map_err(|_| "closed")
            })
            .map(|_| rx)
    };
    let open = |target| connect(target, false);
    assert!(
        open(Target {
            connection: Uuid::new_v4(),
            ..target
        })
        .is_err()
    );
    assert!(
        open(Target {
            run: Run {
                terminal_id: Uuid::new_v4(),
                ..run
            },
            ..target
        })
        .is_err()
    );
    let registry = &a.links.terminals;
    let early = Target {
        attachment: Uuid::new_v4(),
        ..target
    };
    let mut first = open(early).unwrap();
    assert_eq!(first.recv().await.unwrap()[5], 2);
    assert!(
        registry
            .submit(
                early,
                0,
                Input::Input {
                    generation: 1,
                    text: "early".into()
                }
            )
            .unwrap()
            .await
            .is_err()
    );
    assert_eq!(first.recv().await.unwrap(), [0]);
    screen.released.notified().await;
    assert!(screen.text.lock().unwrap().is_empty());

    *screen.local.lock().unwrap() = true;
    let mut conflict = open(Target {
        attachment: Uuid::new_v4(),
        ..target
    })
    .unwrap();
    assert_eq!(conflict.recv().await.unwrap(), [1]);
    assert!(*screen.local.lock().unwrap());
    let mut frames = connect(target, true).unwrap();
    assert_eq!(frames.recv().await.unwrap()[5], 2);
    assert!(open(target).is_err());
    assert!(registry.history(target, 1, 0, 1).await.is_err());
    let send = |seq, op| registry.submit(target, seq, op).unwrap();
    send(
        0,
        Input::Received {
            generation: Some(1),
        },
    )
    .await
    .unwrap();
    send(
        1,
        Input::Input {
            generation: 1,
            text: "a".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(frames.recv().await.unwrap()[5], 1);
    // Withhold the canvas acknowledgement. Keystrokes and history still work.
    send(
        2,
        Input::Paste {
            generation: 1,
            text: "bc".into(),
        },
    )
    .await
    .unwrap();
    send(3, Input::Renew).await.unwrap();
    let band = registry.history(target, 1, 9, 1).await.unwrap();
    assert_eq!(&band[..6], &[2, 1, 0, 0, 0, 9]);
    assert!(frames.try_recv().is_err());
    send(
        4,
        Input::Received {
            generation: Some(1),
        },
    )
    .await
    .unwrap();
    assert_eq!(frames.recv().await.unwrap()[5], 1);
    assert_eq!(screen.text.lock().unwrap().as_str(), "abc");
    send(5, Input::Received { generation: None }).await.unwrap();
    send(
        6,
        Input::Resize {
            generation: 1,
            cols: 90,
            rows: 24,
        },
    )
    .await
    .unwrap();
    let resized = frames.recv().await.unwrap();
    assert_eq!((resized[1], resized[5], resized[6]), (2, 2, 90));
    assert!(registry.history(target, 2, 1, 1).await.is_err());
    send(
        7,
        Input::Received {
            generation: Some(2),
        },
    )
    .await
    .unwrap();
    assert!(registry.history(target, 1, 1, 1).await.is_err());
    send(
        8,
        Input::Input {
            generation: 2,
            text: "d".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(frames.recv().await.unwrap()[5], 1);
    a.links.suspend();
    assert!(registry.submit(target, 9, Input::Renew).is_err());
    assert_eq!(frames.recv().await.unwrap(), [0]);
    screen.released.notified().await;
    assert_eq!(screen.text.lock().unwrap().as_str(), "abcd");

    let reclaim = Target {
        viewer_epoch: 1,
        attachment: Uuid::new_v4(),
        ..target
    };
    let mut reclaimed = open(reclaim).unwrap();
    assert_eq!(reclaimed.recv().await.unwrap()[5], 2);
    registry
        .submit(
            reclaim,
            0,
            Input::Received {
                generation: Some(1),
            },
        )
        .unwrap()
        .await
        .unwrap();
    screen.lease.lock().unwrap().as_ref().unwrap().retire();
    assert_eq!(reclaimed.recv().await.unwrap(), [0]);
    screen.released.notified().await;
    assert!(viewer.session().unwrap().connected());
    for release in [true, false] {
        let new = Target {
            viewer_epoch: 1,
            attachment: Uuid::new_v4(),
            ..target
        };
        let mut frames = open(new).unwrap();
        assert_eq!(frames.recv().await.unwrap()[5], 2);
        if release {
            registry
                .submit(new, 0, Input::Release)
                .unwrap()
                .await
                .unwrap();
        } else {
            a.links.perform(Action::Remove { pairing }).await.unwrap();
        }
        let end = frames.recv().await.unwrap();
        if release {
            assert_eq!(end, [0]);
        } else {
            assert!(end.is_empty());
        }
        screen.released.notified().await;
        assert!(registry.submit(new, 1, Input::Renew).is_err());
    }
    let removed = serde_json::to_value(a.links.snapshot(0, "A".into())).unwrap();
    assert_eq!(removed["devices"], serde_json::json!([]));
    tokio::join!(a.close(), b.close());
}
