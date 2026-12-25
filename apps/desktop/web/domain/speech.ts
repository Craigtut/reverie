// Wire contract shared with reverie-speech/src/contracts.rs.
export type ProvisionPhase = 'downloading' | 'optimizing';

// Engine lifecycle, internally tagged on `kind` to match the Rust enum.
export type EngineState =
  | { kind: 'unavailable'; reason: string }
  | {
      kind: 'provisioning';
      phase: ProvisionPhase;
      progress?: { received: number; total: number; automatic: boolean };
    }
  | { kind: 'needsSetup'; bytes: number }
  | { kind: 'ready' }
  | { kind: 'error'; message: string };

// Collapsed availability for voice surfaces (dispatch, settings) so each stops
// re-deriving readiness from raw engine state. `voiceEnabled` off reads as
// unavailable (the model may still be cached, but the user has opted out).
export type VoiceAvailability = EngineState['kind'];

export function voiceAvailability(engine: EngineState, voiceEnabled = true): VoiceAvailability {
  if (!voiceEnabled) return 'unavailable';
  return engine.kind;
}

// The honest one-time-setup stage label, shared by settings and dispatch so the
// copy never drifts. Kept short; callers add their own surrounding sentence.
export function provisioningLabel(phase: ProvisionPhase): string {
  return phase === 'optimizing' ? 'Preparing voice input' : 'Downloading the speech model';
}

// The product of a capture: finished transcript plus light diagnostics.
export interface TranscriptResult {
  text: string;
  audioSeconds: number;
  processingSeconds: number;
}

// macOS microphone (TCC) authorization (serialized as a bare string).
export type MicPermission = 'granted' | 'denied' | 'undetermined';

// Live per-capture signal streamed over a Tauri Channel while recording.
export type CaptureSignal =
  | { kind: 'level'; rms: number }
  | { kind: 'preview'; text: string }
  | { kind: 'error'; message: string };

// Terminal paste can run without bracketed paste. Drop all control characters,
// including line breaks, so a dictation never carries a submit keystroke.
export function dictationText(text: string): string {
  return text.replace(/[\p{Cc}\p{Zl}\p{Zp}]+/gu, ' ').trim();
}

export function downloadLabel(bytes: number): string {
  return `Download voice model (${Math.ceil(bytes / 1_000_000)} MB)`;
}

export function voiceModelStatus(engine: EngineState): string {
  switch (engine.kind) {
    case 'unavailable':
      return 'Unavailable';
    case 'needsSetup':
      return 'Not installed';
    case 'ready':
      return 'Installed';
    case 'error':
      return 'Setup failed';
    case 'provisioning': {
      const { progress } = engine;
      return progress && progress.total > 0
        ? `Downloading · ${Math.floor((100 * progress.received) / progress.total)}%`
        : provisioningLabel(engine.phase);
    }
  }
}
