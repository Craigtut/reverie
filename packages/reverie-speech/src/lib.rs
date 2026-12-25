//! Local speech input. Only the caller decides where a transcript goes.
#[cfg(speech_native)]
mod asr;
#[cfg(all(speech_native, target_os = "ios"))]
pub use asr::authorize_microphone;
mod contracts;
pub use contracts::*;
#[cfg(feature = "capture")]
mod capture;
mod engine;
#[cfg(speech_native)]
mod preview;

pub use engine::{EventSink, SignalSink, SpeechEngine, SpeechHandle};

/// Whether this build includes a local decoder. The engine reports runtime
/// compatibility, permissions and installation state separately.
pub const NATIVE_SPEECH: bool = cfg!(speech_native);

/// The available microphone input device names, for the device picker. Empty in
/// a build without the `capture` feature.
pub fn list_input_devices() -> Vec<String> {
    #[cfg(feature = "capture")]
    {
        capture::list_input_devices()
    }
    #[cfg(not(feature = "capture"))]
    {
        Vec::new()
    }
}
