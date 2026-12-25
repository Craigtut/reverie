use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Opaque handle for a single capture, generated per `start_capture`. Carried by
/// every signal and the final result so a stale/concurrent capture can never be
/// mistaken for the active one (the same stale-guard idea the terminal runtime
/// uses for terminal ids).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CaptureId(pub Uuid);

impl CaptureId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for CaptureId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProvisionPhase {
    Downloading,
    Optimizing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub received: u64,
    pub total: u64,
    pub automatic: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EngineState {
    Unavailable {
        reason: String,
    },
    NeedsSetup {
        bytes: u64,
    },
    Provisioning {
        phase: ProvisionPhase,
        #[serde(skip_serializing_if = "Option::is_none")]
        progress: Option<DownloadProgress>,
    },
    Ready,
    Error {
        message: String,
        #[serde(skip)]
        retry_on_reconnect: bool,
    },
}

/// The sole product of the foundation: a finished transcript plus light
/// diagnostics. No routing, no side effects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptResult {
    pub text: String,
    /// Seconds of audio that were captured.
    pub audio_seconds: f32,
    /// Wall-clock seconds the engine spent transcribing (for an in-app latency
    /// readout; not the same as audio length).
    pub processing_seconds: f32,
}

/// macOS microphone (TCC) authorization, surfaced so the UI can show a
/// "grant access" affordance that deep-links System Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MicPermission {
    /// The user has granted microphone access.
    Granted,
    /// The user has denied access; capture cannot start until they change it.
    Denied,
    /// Not yet decided; the first capture will trigger the system prompt.
    Undetermined,
}

/// Lightweight, high-frequency signal streamed over a per-capture Tauri
/// `Channel` while a capture is live (kept off the JSON event bus, the same
/// split the terminal uses for frames vs lifecycle events).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CaptureSignal {
    /// RMS level of the most recent audio chunk, for a UI listening meter.
    Level { rms: f32 },
    /// Replace the display-only preview for this capture.
    Preview { text: String },
    /// Sent only to the webview that owns this capture.
    Error { message: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    // The frontend `EngineState` union (apps/desktop/web/domain/speech.ts) is hand
    // mirrored from this enum, so pin the wire shape: `kind` tag + a bare-string
    // `phase`. A change here without the matching TS edit would silently break the
    // provisioning UI.
    #[test]
    fn provisioning_serializes_with_phase() {
        let downloading = serde_json::to_value(EngineState::Provisioning {
            phase: ProvisionPhase::Downloading,
            progress: Some(DownloadProgress {
                received: 42,
                total: 84,
                automatic: true,
            }),
        })
        .unwrap();
        assert_eq!(downloading["progress"]["received"], 42);
        assert_eq!(downloading["kind"], "provisioning");
        assert_eq!(downloading["phase"], "downloading");

        let optimizing = serde_json::to_value(EngineState::Provisioning {
            phase: ProvisionPhase::Optimizing,
            progress: None,
        })
        .unwrap();
        assert_eq!(optimizing["phase"], "optimizing");
    }

    #[test]
    fn ready_stays_a_bare_tag() {
        let ready = serde_json::to_value(EngineState::Ready).unwrap();
        assert_eq!(ready["kind"], "ready");
    }
}
