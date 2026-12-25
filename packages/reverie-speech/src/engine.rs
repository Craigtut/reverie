//! The command channel is the only way to touch the microphone or model.
//! Capture owns the stream. A separate decoder serializes provisioning and inference.
use crate::{CaptureId, CaptureSignal, EngineState, MicPermission, TranscriptResult};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Sender, channel},
    },
};

pub type EventSink = Arc<dyn Fn(EngineState) + Send + Sync>;
pub type SignalSink = Arc<dyn Fn(CaptureSignal) + Send + Sync>;

#[cfg_attr(not(speech_native), allow(dead_code))]
enum Command {
    Provision {
        automatic: bool,
        cancelled: Arc<AtomicBool>,
    },
    Start(SignalSink, bool, Sender<Result<CaptureId, String>>),
    Stop(CaptureId, Sender<Result<TranscriptResult, String>>),
    Cancel(CaptureId),
    Device(Option<String>),
    Suspend,
    Shutdown,
}

pub struct SpeechEngine {
    handle: SpeechHandle,
    cancel_download: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct SpeechHandle {
    commands: Sender<Command>,
    state: Arc<Mutex<EngineState>>,
}

impl SpeechEngine {
    pub fn new(cache: PathBuf, events: EventSink) -> Self {
        let (commands, rx) = channel();
        #[cfg(speech_native)]
        let state = Arc::new(Mutex::new(crate::asr::initial_state(&cache)));
        #[cfg(not(speech_native))]
        let state = {
            let _ = (cache, events, rx);
            Arc::new(Mutex::new(EngineState::Unavailable {
                reason: "Voice is unavailable on this device.".into(),
            }))
        };
        #[cfg(speech_native)]
        if !matches!(*state.lock().unwrap(), EngineState::Unavailable { .. }) {
            let shared = state.clone();
            let preload = matches!(*state.lock().unwrap(), EngineState::Provisioning { .. });
            if std::thread::Builder::new()
                .name("reverie-speech".into())
                .spawn(move || worker::run(cache, events, rx, shared, preload))
                .is_err()
            {
                *state.lock().unwrap() = EngineState::Unavailable {
                    reason: "Couldn't start the speech worker.".into(),
                };
            }
        }
        Self {
            handle: SpeechHandle { commands, state },
            cancel_download: Arc::default(),
        }
    }
    pub fn handle(&self) -> SpeechHandle {
        self.handle.clone()
    }
    pub fn state(&self) -> EngineState {
        self.handle.state.lock().unwrap().clone()
    }
    pub fn model_bytes(&self) -> u64 {
        #[cfg(speech_native)]
        {
            crate::asr::cache::size()
        }
        #[cfg(not(speech_native))]
        {
            0
        }
    }
    pub fn provision(&self) {
        self.install(false);
    }
    pub fn provision_automatically(&self) {
        self.install(true);
    }
    #[cfg(speech_native)]
    fn install(&self, automatic: bool) {
        let mut state = self.handle.state.lock().unwrap();
        match *state {
            EngineState::NeedsSetup { .. } => (),
            EngineState::Error {
                retry_on_reconnect, ..
            } if !automatic || retry_on_reconnect => (),
            _ => return,
        }
        self.cancel_download.store(false, Ordering::Release);
        // Reserve the job before enqueueing. Startup, network changes and a
        // manual tap can all request the same model at once.
        *state = EngineState::Provisioning {
            phase: crate::ProvisionPhase::Downloading,
            progress: Some(crate::DownloadProgress {
                received: 0,
                total: crate::asr::cache::size(),
                automatic,
            }),
        };
        if self
            .handle
            .commands
            .send(Command::Provision {
                automatic,
                cancelled: self.cancel_download.clone(),
            })
            .is_err()
        {
            *state = EngineState::Error {
                message: "Speech worker stopped.".into(),
                retry_on_reconnect: false,
            };
        }
    }
    #[cfg(not(speech_native))]
    fn install(&self, _: bool) {}
    pub fn cancel_provision(&self, automatic_only: bool) {
        if let EngineState::Provisioning {
            progress: Some(progress),
            ..
        } = &*self.handle.state.lock().unwrap()
        {
            if !automatic_only || progress.automatic {
                self.cancel_download.store(true, Ordering::Release);
            }
        }
    }
    pub fn set_input_device(&self, device: Option<String>) {
        let _ = self.handle.commands.send(Command::Device(device));
    }
    pub fn suspend(&self) {
        let _ = self.handle.commands.send(Command::Suspend);
    }
    pub fn mic_permission(&self) -> MicPermission {
        #[cfg(all(speech_native, target_vendor = "apple"))]
        {
            crate::asr::permission()
        }
        #[cfg(not(all(speech_native, target_vendor = "apple")))]
        {
            MicPermission::Undetermined
        }
    }
}

impl Drop for SpeechEngine {
    fn drop(&mut self) {
        // Never block app exit on a model download.
        let _ = self.handle.commands.send(Command::Shutdown);
    }
}

impl SpeechHandle {
    fn request<T>(
        &self,
        make: impl FnOnce(Sender<Result<T, String>>) -> Command,
    ) -> Result<T, String> {
        let (tx, rx) = channel();
        self.commands
            .send(make(tx))
            .map_err(|_| "Speech worker stopped.")?;
        rx.recv().map_err(|_| "Speech worker stopped.")?
    }
    pub fn start_capture(&self, signal: SignalSink, preview: bool) -> Result<CaptureId, String> {
        if !matches!(*self.state.lock().unwrap(), EngineState::Ready) {
            return Err("Speech isn't ready yet.".into());
        }
        self.request(|reply| Command::Start(signal, preview, reply))
    }
    pub fn stop_capture(&self, id: CaptureId) -> Result<TranscriptResult, String> {
        self.request(|reply| Command::Stop(id, reply))
    }
    pub fn cancel_capture(&self, id: CaptureId) {
        let _ = self.commands.send(Command::Cancel(id));
    }
}

#[cfg(any(speech_native, test))]
#[derive(Default)]
struct Recording<T>(Option<(CaptureId, T)>);

#[cfg(any(speech_native, test))]
impl<T> Recording<T> {
    fn start(&mut self, open: impl FnOnce() -> Result<T, String>) -> Result<CaptureId, String> {
        if self.0.is_some() {
            return Err("Another recording is in progress.".into());
        }
        let id = CaptureId::new();
        self.0 = Some((id, open()?));
        Ok(id)
    }
    fn take(&mut self, id: CaptureId) -> Option<T> {
        if self.0.as_ref()?.0 != id {
            return None;
        }
        self.0.take().map(|(_, v)| v)
    }
}

#[cfg(speech_native)]
mod worker {
    use super::*;
    use crate::{
        asr,
        capture::Capture,
        preview::{LivePreview, WINDOW_SECONDS},
    };
    use std::{
        sync::mpsc::{Receiver, RecvTimeoutError},
        time::{Duration, Instant},
    };

    struct Active {
        mic: Capture,
        signal: SignalSink,
        since: Instant,
        preview: Option<LivePreview>,
    }

    fn transcribe(active: Active, decoder: &asr::Decoder) -> Result<TranscriptResult, String> {
        let samples = active.mic.finish()?;
        let audio_seconds = samples.len() as f32 / 16000.;
        let start = Instant::now();
        let text = if samples.len() < 3200 || !samples.iter().any(|v| v.abs() > 0.001) {
            String::new()
        } else {
            decoder.decode(samples)?
        };
        Ok(TranscriptResult {
            text,
            audio_seconds,
            processing_seconds: start.elapsed().as_secs_f32(),
        })
    }

    pub(super) fn run(
        cache: PathBuf,
        events: EventSink,
        rx: Receiver<Command>,
        state: Arc<Mutex<EngineState>>,
        preload: bool,
    ) {
        let Ok(decoder) = asr::Decoder::spawn(cache, events.clone(), state.clone()) else {
            let unavailable = EngineState::Unavailable {
                reason: "Couldn't start the decoder.".into(),
            };
            *state.lock().unwrap() = unavailable.clone();
            events(unavailable);
            return;
        };
        if preload {
            let _ = decoder.warm();
        }
        let mut recording = Recording::<Active>(None);
        let mut device: Option<String> = None;
        let abort = |recording: &mut Recording<Active>, message: &str| {
            if let Some((_, active)) = recording.0.take() {
                (active.signal)(CaptureSignal::Error {
                    message: message.to_owned(),
                });
            }
        };
        loop {
            let command = if let Some((_, active)) = recording.0.as_mut() {
                if matches!(*state.lock().unwrap(), EngineState::Error { .. }) {
                    abort(
                        &mut recording,
                        "Couldn’t prepare the speech model. Retry setup in Settings.",
                    );
                    continue;
                }
                let rms = active.mic.drain_rms();
                if active.mic.failed() {
                    abort(&mut recording, "Microphone disconnected.");
                    continue;
                }
                if active.since.elapsed() >= Duration::from_secs(120)
                    || active.mic.audio_seconds() >= 120.
                {
                    abort(
                        &mut recording,
                        "Recording stopped at two minutes. Try a shorter message.",
                    );
                    continue;
                }
                (active.signal)(CaptureSignal::Level { rms });
                if let Some(preview) = &mut active.preview {
                    let ready = matches!(*state.lock().unwrap(), EngineState::Ready);
                    if let Some(text) =
                        preview.update(active.mic.audio_seconds(), rms, ready, || {
                            decoder.preview(active.mic.recent(WINDOW_SECONDS))
                        })
                    {
                        (active.signal)(CaptureSignal::Preview { text });
                    }
                }
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                    Ok(cmd) => cmd,
                }
            } else if let Ok(cmd) = rx.recv() {
                cmd
            } else {
                break;
            };
            match command {
                Command::Provision {
                    automatic,
                    cancelled,
                } => {
                    decoder.install(automatic, cancelled);
                }
                Command::Device(name) => device = name,
                Command::Start(signal, preview, reply) => {
                    let result = recording.start(|| {
                        if !matches!(*state.lock().unwrap(), EngineState::Ready) {
                            return Err("Speech isn't ready.".into());
                        }
                        let mic = Capture::start(device.as_deref())?;
                        decoder.warm()?;
                        Ok(Active {
                            mic,
                            signal,
                            since: Instant::now(),
                            preview: preview.then(LivePreview::default),
                        })
                    });
                    if let Err(std::sync::mpsc::SendError(Ok(id))) = reply.send(result) {
                        recording.take(id);
                    }
                }
                Command::Stop(id, reply) => {
                    let result = match recording.take(id) {
                        Some(active) => transcribe(active, &decoder),
                        _ => Err("Recording is no longer active.".into()),
                    };
                    let _ = reply.send(result);
                }
                Command::Cancel(id) => {
                    recording.take(id);
                }
                Command::Suspend => {
                    abort(&mut recording, "Recording interrupted.");
                    decoder.release();
                }
                Command::Shutdown => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(speech_native)]
    #[test]
    fn automatic_install_is_exclusive_and_only_retries_network_interruptions() {
        let (commands, rx) = channel();
        let state = Arc::new(Mutex::new(EngineState::NeedsSetup { bytes: 100 }));
        let engine = SpeechEngine {
            handle: SpeechHandle {
                commands,
                state: state.clone(),
            },
            cancel_download: Arc::default(),
        };
        engine.provision_automatically();
        engine.provision();
        assert!(matches!(
            rx.try_recv(),
            Ok(Command::Provision {
                automatic: true,
                ..
            })
        ));
        assert!(rx.try_recv().is_err());
        engine.cancel_provision(true);
        assert!(engine.cancel_download.load(Ordering::Acquire));

        *state.lock().unwrap() = EngineState::Error {
            message: "retry".into(),
            retry_on_reconnect: false,
        };
        engine.provision_automatically();
        assert!(rx.try_recv().is_err());
        *state.lock().unwrap() = EngineState::Error {
            message: "offline".into(),
            retry_on_reconnect: true,
        };
        engine.provision_automatically();
        assert!(matches!(
            rx.try_recv(),
            Ok(Command::Provision {
                automatic: true,
                ..
            })
        ));
        *state.lock().unwrap() = EngineState::NeedsSetup { bytes: 100 };
        engine.provision();
        assert!(matches!(
            rx.try_recv(),
            Ok(Command::Provision {
                automatic: false,
                ..
            })
        ));
        engine.cancel_provision(true);
        assert!(!engine.cancel_download.load(Ordering::Acquire));
        engine.cancel_provision(false);
        assert!(engine.cancel_download.load(Ordering::Acquire));
    }

    #[test]
    fn stale_commands_and_competing_clients_cannot_take_the_mic() {
        let mut mic = Recording::default();
        assert!(mic.start(|| Err("denied".into())).is_err());
        let a = mic.start(|| Ok(1)).unwrap();
        assert!(mic.start(|| panic!("already open")).is_err());
        assert_eq!(mic.take(a), Some(1));
        let b = mic.start(|| Ok(2)).unwrap();
        assert_eq!(mic.take(a), None);
        assert_eq!(mic.take(b), Some(2));
    }
}
