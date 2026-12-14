use super::super::super::terminal::Screens;
use super::*;
use reverie_peer::link::{Attachment, HISTORY_BYTES, Instruction, Kind};

fn fresh_run() -> Run {
    Run {
        session_id: Uuid::new_v4(),
        terminal_id: Uuid::new_v4(),
    }
}

#[tokio::test]
async fn duplicate_input_retires_only_the_offending_stream() {
    timeout(Duration::from_secs(12), async {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let screen = Arc::new(Screen::default());
        let mut stream = left.open(Kind::Terminal).await.unwrap();
        let attachment = Attachment {
            owner: b.machine.id,
            connection: Uuid::from_bytes(*left.id().as_bytes()),
            run: fresh_run(),
            id: Uuid::new_v4(),
        };
        let encode = |sequence, generation, op, text| {
            Instruction {
                attachment,
                sequence,
                generation,
                op,
            }
            .encode(text)
            .unwrap()
        };
        stream
            .write(&encode(0, 0, Operation::Attach { cols: 80, rows: 24 }, ""))
            .await
            .unwrap();
        let task = tokio::spawn(Screens::default().open(
            right.accept().await.unwrap(),
            b.machine.id,
            right.context(),
            Arc::new(Display(screen.clone())),
        ));
        assert_eq!(
            stream.read(HISTORY_BYTES).await.unwrap().bytes(),
            frame(1, 2)
        );
        stream
            .write(&encode(1, 1, Operation::Applied, ""))
            .await
            .unwrap();
        let key = encode(2, 1, Operation::Input, "once");
        stream.write(&key).await.unwrap();
        assert_eq!(
            stream.read(HISTORY_BYTES).await.unwrap().bytes(),
            frame(1, 1)
        );
        stream.write(&key).await.unwrap();
        assert!(matches!(task.await.unwrap(), Err(Error::Protocol)));
        assert_eq!(screen.count.load(SeqCst), 1);
        assert!(!screen.active.load(SeqCst));
        assert_eq!(b.node.status().snapshot().connected, 1);
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn same_run_replacement_fences_old_input_then_release_allows_reclaim() {
    timeout(Duration::from_secs(12), async {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let screen = Arc::new(Screen::default());
        let owner = control::host(b.machine.id, Arc::new(Display(screen.clone())), None);
        let viewer = Viewer::new(left.context().pairing(), left.context().peer());
        let client = viewer.connect(Arc::new(left)).unwrap();
        let service = tokio::spawn(owner.serve(Arc::new(right), None, "Phone".into()));
        let driver = tokio::spawn({
            let client = client.clone();
            async move { client.run_phone().await }
        });
        control::wait(&viewer, |v| v.workspace.is_some()).await;
        let run = fresh_run();
        let (mut old, mut stale) = client.attach(run, 80, 24).await.unwrap();
        assert_eq!(stale.next().await.unwrap().bytes(), frame(1, 2));
        old.applied(1).await.unwrap();
        old.send(Operation::Input, "first").await.unwrap();
        assert_eq!(stale.next().await.unwrap().bytes(), frame(1, 1));
        let history = old.history();
        // Hold one more key immediately before queue insertion. Replacement
        // must revoke it and end the old stream even with this worker paused.
        let (paused, resume) = Screen::pause(&screen.before);
        old.send(Operation::Input, "pending").await.unwrap();
        paused.await.unwrap();
        let (mut next, mut frames) = client.attach(run, 80, 24).await.unwrap();
        assert!(
            timeout(Duration::from_secs(2), stale.next())
                .await
                .unwrap()
                .is_err()
        );
        assert_eq!(screen.claims.load(SeqCst), 1);
        resume.send(()).unwrap();
        assert_eq!(frames.next().await.unwrap().bytes(), frame(1, 2));
        assert_eq!(screen.count.load(SeqCst), 1);
        next.applied(1).await.unwrap();
        assert!(matches!(
            old.send(Operation::Input, "late").await,
            Err(Delivery::Unsent(Error::Retired))
        ));
        assert!(matches!(
            old.send(Operation::Release, "").await,
            Err(Delivery::Unsent(Error::Retired))
        ));
        assert!(matches!(history.rows(0, 1).await, Err(Error::Retired)));
        next.send(Operation::Paste, "second").await.unwrap();
        assert_eq!(frames.next().await.unwrap().bytes(), frame(1, 1));
        next.send(Operation::Release, "").await.unwrap();
        assert!(matches!(
            next.send(Operation::Input, "late").await,
            Err(Delivery::Unsent(Error::Retired))
        ));
        assert!(matches!(
            next.history().rows(0, 1).await,
            Err(Error::Retired)
        ));
        timeout(Duration::from_secs(2), async {
            while screen.active.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("explicit release must precede idle expiry");
        let (mut fresh, mut output) = client.attach(run, 80, 24).await.unwrap();
        assert_eq!(output.next().await.unwrap().bytes(), frame(1, 2));
        fresh.applied(1).await.unwrap();
        fresh.send(Operation::Input, "third").await.unwrap();
        assert_eq!(output.next().await.unwrap().bytes(), frame(1, 1));
        assert_eq!(screen.count.load(SeqCst), 3);
        assert_eq!(screen.claims.load(SeqCst), 3);
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
        let _ = driver.await.unwrap();
        let _ = service.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn same_run_open_waits_for_owner_even_if_first_frames_are_unpolled() {
    timeout(Duration::from_secs(12), async {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let viewer = Viewer::new(left.context().pairing(), left.context().peer());
        let client = viewer.connect(Arc::new(left)).unwrap();
        let run = fresh_run();
        let screens = Screens::default();
        let screen = Arc::new(Screen::default());
        let serve = |stream| {
            tokio::spawn(screens.clone().open(
                stream,
                b.machine.id,
                right.context(),
                Arc::new(Display(screen.clone())),
            ))
        };
        // Hold A before its header reaches Screens. If B could open now, the
        // owner could register B first and then replace it with delayed A.
        let (_old, _unpolled) = client.attach(run, 80, 24).await.unwrap();
        let delayed = right.accept().await.unwrap();
        let mut newer = Box::pin(client.attach(run, 80, 24));
        assert!(
            timeout(Duration::from_millis(500), &mut newer)
                .await
                .is_err()
        );
        // A pending run cannot block unrelated tabs.
        let _other = client.attach(fresh_run(), 80, 24).await.unwrap();
        let _other_stream = right.accept().await.unwrap();
        let first = serve(delayed);
        let (mut input, mut frames) = newer.await.unwrap();
        let second = serve(right.accept().await.unwrap());
        assert!(matches!(first.await.unwrap(), Err(Error::Retired)));
        assert_eq!(frames.next().await.unwrap().bytes(), frame(1, 2));
        input.applied(1).await.unwrap();
        input.send(Operation::Input, "new").await.unwrap();
        assert_eq!(frames.next().await.unwrap().bytes(), frame(1, 1));
        input.send(Operation::Release, "").await.unwrap();
        second.await.unwrap().unwrap();
        assert_eq!(screen.count.load(SeqCst), 1);
        assert_eq!(screen.claims.load(SeqCst), 2);
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn suspended_waiter_cannot_open_after_earlier_stream_resets() {
    timeout(Duration::from_secs(12), async {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let viewer = Viewer::new(left.context().pairing(), left.context().peer());
        let client = viewer.connect(Arc::new(left)).unwrap();
        let run = fresh_run();
        let (input, _unpolled) = client.attach(run, 80, 24).await.unwrap();
        let delayed = right.accept().await.unwrap();
        drop(input);
        let mut waiting = Box::pin(client.attach(run, 80, 24));
        // Poll the waiter in the original epoch, then suspend it before the
        // owner acknowledges the first stream's reset.
        tokio::select! {
            biased;
            _ = &mut waiting => panic!("opened before reset"),
            _ = std::future::ready(()) => viewer.suspend(),
        }
        assert!(matches!(waiting.await, Err(Error::Retired)));
        drop(delayed);
        let (_fresh, mut frames) = client.attach(run, 80, 24).await.unwrap();
        let mut next = right.accept().await.unwrap();
        next.write(&frame(1, 2)).await.unwrap();
        assert_eq!(frames.next().await.unwrap().bytes(), frame(1, 2));
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn silent_owner_blocks_same_run_retry_even_after_a_late_seed() {
    timeout(Duration::from_secs(26), async {
        let (a, b, left, right) = pair(DeviceKind::Phone).await;
        let viewer = Viewer::new(left.context().pairing(), left.context().peer());
        let client = viewer.connect(Arc::new(left)).unwrap();
        let run = fresh_run();
        let start = tokio::time::Instant::now();
        let (mut input, mut frames) = client.attach(run, 80, 24).await.unwrap();
        let mut silent = right.accept().await.unwrap();
        let _attach = silent
            .read(reverie_peer::link::TERMINAL_BYTES)
            .await
            .unwrap();
        let waiting = tokio::time::Instant::now();
        assert!(matches!(
            client.attach(run, 80, 24).await,
            Err(Error::Timeout)
        ));
        assert!(waiting.elapsed() >= Duration::from_secs(6));

        // No bytes have arrived. The transport's partial-frame timer must
        // not fire after ten seconds or allow the retry to pass this opener.
        assert!(matches!(frames.next().await, Err(Error::Timeout)));
        assert!(start.elapsed() >= Duration::from_secs(16));
        assert!(matches!(
            client.attach(run, 80, 24).await,
            Err(Error::Retired)
        ));
        // The reset can reach the owner either before or after its write.
        let _ = silent.write(&frame(1, 2)).await;
        drop(silent);
        assert!(matches!(frames.next().await, Err(Error::Retired)));
        assert!(matches!(
            input.applied(1).await,
            Err(Delivery::Unsent(Error::Retired))
        ));
        drop((input, frames));

        // Even after a fresh tab succeeds, the unanswered run must wait
        // for a new connection. Neither timeout issued a second attach.
        let other = fresh_run();
        let (_input, mut output) = client.attach(other, 80, 24).await.unwrap();
        let mut next = right.accept().await.unwrap();
        let header = next.read(reverie_peer::link::TERMINAL_BYTES).await.unwrap();
        assert!(
            Instruction::decode(header.bytes())
                .unwrap()
                .0
                .attachment
                .run
                == other
        );
        next.write(&frame(1, 2)).await.unwrap();
        assert_eq!(output.next().await.unwrap().bytes(), frame(1, 2));
        assert!(matches!(
            client.attach(run, 80, 24).await,
            Err(Error::Retired)
        ));
        a.node.shutdown().await.unwrap();
        b.node.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}
