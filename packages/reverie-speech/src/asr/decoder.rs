//! The decoder owns all model access on one thread. Warm-up may take seconds,
//! but recording, level metering and cancellation never wait for it.
use super::{Model, cache, prepare};
use crate::{EngineState, EventSink, capture::PreviewAudio};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};

enum Request {
    Install {
        automatic: bool,
        cancelled: Arc<AtomicBool>,
    },
    Warm,
    Preview(PreviewAudio, Sender<Option<String>>),
    Decode(Vec<f32>, Sender<Result<String, String>>),
    Release,
}

pub(crate) struct Decoder(Sender<Request>);

impl Decoder {
    pub(crate) fn spawn(
        cache_dir: PathBuf,
        events: EventSink,
        state: Arc<Mutex<EngineState>>,
    ) -> std::io::Result<Self> {
        let set = move |next: EngineState| {
            *state.lock().unwrap() = next.clone();
            events(next);
        };
        Self::start(move |install| {
            let cancelled = || {
                install
                    .as_ref()
                    .is_some_and(|(_, flag)| flag.load(Ordering::Acquire))
            };
            let automatic = install.as_ref().is_some_and(|(auto, _)| *auto);
            match prepare(&cache_dir, install.is_some(), automatic, &set, cancelled) {
                Ok(model) => {
                    set(EngineState::Ready);
                    model
                }
                Err(_) if cancelled() => {
                    set(EngineState::NeedsSetup {
                        bytes: cache::size(),
                    });
                    None
                }
                Err(error) => {
                    let retry_on_reconnect = automatic && matches!(error, cache::Failure::Network);
                    let message = match error {
                        cache::Failure::Network => {
                            "Couldn't download the speech model. Check your connection and retry."
                                .into()
                        }
                        cache::Failure::Local(message) => message,
                    };
                    set(EngineState::Error {
                        message,
                        retry_on_reconnect,
                    });
                    None
                }
            }
        })
    }

    fn start(
        load: impl Fn(Option<(bool, Arc<AtomicBool>)>) -> Option<Model> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("reverie-decoder".into())
            .spawn(move || {
                let mut model = None;
                for request in rx {
                    match request {
                        Request::Install {
                            automatic,
                            cancelled,
                        } => model = load(Some((automatic, cancelled))),
                        Request::Warm => {
                            if model.is_none() {
                                model = load(None);
                            }
                        }
                        Request::Preview(audio, reply) => {
                            let text = model.as_mut().and_then(|model| {
                                let samples = audio.resample().ok()?;
                                model.transcribe(&samples).ok()
                            });
                            let _ = reply.send(text);
                        }
                        Request::Decode(samples, reply) => {
                            let result = model
                                .as_mut()
                                .ok_or_else(|| "Couldn't prepare voice input.".to_owned())
                                .and_then(|model| model.transcribe(&samples));
                            let _ = reply.send(result);
                        }
                        Request::Release => model = None,
                    }
                }
            })?;
        Ok(Self(tx))
    }

    pub(crate) fn install(&self, automatic: bool, cancelled: Arc<AtomicBool>) {
        let _ = self.0.send(Request::Install {
            automatic,
            cancelled,
        });
    }

    pub(crate) fn warm(&self) -> Result<(), String> {
        self.0
            .send(Request::Warm)
            .map_err(|_| "Speech decoder stopped.".into())
    }

    pub(crate) fn release(&self) {
        let _ = self.0.send(Request::Release);
    }

    pub(crate) fn preview(&self, audio: PreviewAudio) -> Receiver<Option<String>> {
        let (tx, rx) = channel();
        let _ = self.0.send(Request::Preview(audio, tx));
        rx
    }

    pub(crate) fn decode(&self, samples: Vec<f32>) -> Result<String, String> {
        let (tx, rx) = channel();
        self.0
            .send(Request::Decode(samples, tx))
            .map_err(|_| "Speech decoder stopped.")?;
        rx.recv().map_err(|_| "Speech decoder stopped.")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn capture_can_start_and_suspend_while_decoder_is_blocked() {
        let (entered, loading) = channel();
        let (resume, blocked) = channel();
        let decoder = Decoder::start(move |_| {
            entered.send(()).unwrap();
            blocked.recv_timeout(Duration::from_secs(3)).unwrap();
            None
        })
        .unwrap();
        decoder.warm().unwrap();
        loading.recv_timeout(Duration::from_secs(2)).unwrap();
        decoder.release();
        resume.send(()).unwrap();
        assert!(decoder.decode(vec![]).is_err());
    }
}
