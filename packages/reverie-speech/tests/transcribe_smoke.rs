//! A missing model must never cause an implicit network request.
#![cfg(speech_native)]
use reverie_speech::{EngineState, SpeechEngine};
use std::sync::Arc;

#[test]
fn setup_requires_consent() {
    let dir = tempfile::tempdir().unwrap();
    let engine = SpeechEngine::new(dir.path().into(), Arc::new(|_| {}));
    assert!(matches!(engine.state(), EngineState::NeedsSetup { bytes } if bytes > 400_000_000));
    assert!(
        engine
            .handle()
            .start_capture(Arc::new(|_| {}), false)
            .is_err()
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[test]
#[ignore = "downloads the full Nano model into a temporary cache"]
fn interrupt_resume_verify_and_reopen() {
    use std::sync::mpsc::channel;
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    for install in [true, false] {
        let (tx, rx) = channel();
        let engine = SpeechEngine::new(
            dir.path().into(),
            Arc::new(move |event| {
                let _ = tx.send(event);
            }),
        );
        if install {
            engine.provision_automatically();
        }
        let mut interrupted_at = None;
        let mut resumed = false;
        loop {
            match rx.recv_timeout(Duration::from_secs(300)).unwrap() {
                EngineState::Ready => {
                    assert!(!install || resumed, "download never resumed");
                    break;
                }
                EngineState::Provisioning {
                    progress: Some(progress),
                    ..
                } if install => {
                    assert!(progress.automatic);
                    if interrupted_at.is_none() && progress.received >= 1_000_000 {
                        interrupted_at = Some(progress.received);
                        engine.cancel_provision(true);
                    } else if resumed {
                        assert!(progress.received >= interrupted_at.unwrap());
                    }
                }
                EngineState::NeedsSetup { .. } if interrupted_at.is_some() && !resumed => {
                    resumed = true;
                    engine.provision_automatically();
                }
                EngineState::Provisioning { .. } => continue,
                event => panic!("{event:?}"),
            }
        }
    }
}
