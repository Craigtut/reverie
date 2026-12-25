//! One model format per target. Both engines consume mono 16 kHz audio.
#[cfg(target_vendor = "apple")]
mod apple;
pub(crate) mod cache;
mod decoder;
pub(crate) use decoder::Decoder;
#[cfg(not(target_vendor = "apple"))]
mod gguf;
#[cfg(target_os = "ios")]
pub use apple::authorize_microphone;
#[cfg(target_vendor = "apple")]
pub(crate) use apple::*;
#[cfg(not(target_vendor = "apple"))]
pub(crate) use gguf::*;

use crate::{EngineState, ProvisionPhase};
use std::path::Path;

pub(crate) fn initial_state(dir: &Path) -> EngineState {
    if !supported() {
        EngineState::Unavailable {
            reason: "Voice needs Apple silicon with macOS 14 or iOS 17 or later.".into(),
        }
    } else if cache::complete(dir) {
        // Mobile can accept a request with the weights on disk. Verify and
        // load on demand so opening a viewer doesn't allocate a decoder.
        if cfg!(any(target_os = "android", target_os = "ios")) {
            EngineState::Ready
        } else {
            EngineState::Provisioning {
                phase: ProvisionPhase::Optimizing,
                progress: None,
            }
        }
    } else {
        EngineState::NeedsSetup {
            bytes: cache::size(),
        }
    }
}

fn prepare(
    dir: &Path,
    download: bool,
    automatic: bool,
    notify: impl Fn(EngineState),
    cancelled: impl Fn() -> bool,
) -> Result<Option<Model>, cache::Failure> {
    let preparing = || {
        notify(EngineState::Provisioning {
            phase: ProvisionPhase::Optimizing,
            progress: None,
        })
    };
    if !download {
        preparing();
    }
    let total = cache::size();
    cache::ensure(
        dir,
        download,
        |received| {
            notify(EngineState::Provisioning {
                phase: ProvisionPhase::Downloading,
                progress: Some(crate::DownloadProgress {
                    received,
                    total,
                    automatic,
                }),
            })
        },
        cancelled,
    )?;
    if download && cfg!(any(target_os = "ios", target_os = "android")) {
        // Installing files on launch doesn't need to allocate a decoder.
        return Ok(None);
    }
    if download {
        preparing();
    }
    Model::load(dir).map(Some).map_err(cache::Failure::Local)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a 16 kHz mono spoken NANO_WAV, downloads if NANO_DIR is unset"]
    fn transcribe_speech() {
        let cache = tempfile::tempdir().unwrap();
        let dir = std::env::var_os("NANO_DIR");
        let path = dir.as_deref().map(Path::new).unwrap_or(cache.path());
        let start = std::time::Instant::now();
        cache::ensure(path, dir.is_none(), |_| {}, || false).unwrap();
        eprintln!("model verification elapsed {:?}", start.elapsed());

        let mut wav = hound::WavReader::open(std::env::var("NANO_WAV").unwrap()).unwrap();
        assert_eq!((wav.spec().channels, wav.spec().sample_rate), (1, 16000));
        let samples = wav
            .samples::<i16>()
            .map(|v| f32::from(v.unwrap()) / 32768.)
            .collect::<Vec<_>>();
        let load = std::time::Instant::now();
        let decoder = Decoder::spawn(
            path.to_owned(),
            std::sync::Arc::new(|_| {}),
            std::sync::Arc::new(std::sync::Mutex::new(EngineState::Ready)),
        )
        .unwrap();
        decoder.warm().unwrap();
        let short = crate::capture::PreviewAudio::recent(
            &samples[..samples.len().min(80_000)],
            16_000,
            crate::preview::WINDOW_SECONDS,
        );
        let partial = decoder.preview(short);
        assert!(!partial.recv().unwrap().unwrap().trim().is_empty());
        eprintln!("load and first preview elapsed {:?}", load.elapsed());
        let transcript = decoder.decode(samples.clone()).unwrap();
        assert!(!transcript.trim().is_empty());
        assert!(!decoder.decode(samples).unwrap().trim().is_empty());
    }
}
