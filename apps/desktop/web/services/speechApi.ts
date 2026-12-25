// Typed client for the on-device speech foundation: thin wrappers over the
// Tauri commands/events in `apps/shared/speech.rs`, consistent with terminalApi.ts.

import type {
  CaptureSignal,
  EngineState,
  MicPermission,
  TranscriptResult,
  WorkspaceShellSnapshot,
} from '../domain';
import { appRuntimeMode, invoke, listen, type UnlistenFn } from './runtime';

// The available microphone input device names, for the device picker.
export function listAudioInputDevices(): Promise<string[]> {
  return invoke<string[]>('list_audio_input_devices');
}

// Choose the microphone input device (null = system default): persists it and
// pushes it to the live engine. Returns the refreshed workspace snapshot.
export function setVoiceInputDevice(device: string | null): Promise<WorkspaceShellSnapshot> {
  return invoke<WorkspaceShellSnapshot>('set_voice_input_device', { device });
}

// Current engine state, for an initial paint. Live changes arrive via the
// `speech_engine_state` event (see onSpeechEngineState).
export function speechEngineStatus(): Promise<EngineState> {
  return invoke<EngineState>('speech_engine_status');
}

// Re-kick provisioning (a retry after an error). Idempotent.
export function speechProvision(): Promise<EngineState> {
  return invoke<EngineState>('speech_provision');
}

// Current microphone authorization, for the permission affordance.
export function speechMicPermissionStatus(): Promise<MicPermission> {
  return invoke<MicPermission>('speech_mic_permission_status');
}

// A mobile permission sheet can suspend the app. Wait for its dismissal before
// sending a capture request, and let the initiating view cancel in between.
export function speechAuthorizeMicrophone(): Promise<void> {
  return invoke<void>('speech_authorize_microphone');
}

// Preview text is disposable. Only speechStopCapture returns a transcript for insertion.
export async function speechStartCapture(
  onSignal: (signal: CaptureSignal) => void,
  preview = false,
): Promise<string> {
  // The live signal flows over a Tauri Channel (kept off the JSON event bus, the
  // same split the terminal uses for frames). Only the native runtime has
  // Channels; in the browser harness the engine is Unavailable anyway.
  let channel: unknown;
  if (appRuntimeMode() === 'tauri') {
    const { Channel } = await import('@tauri-apps/api/core');
    const live = new Channel<CaptureSignal>();
    live.onmessage = onSignal;
    channel = live;
  }
  return invoke<string>('speech_start_capture', { onSignal: channel, preview });
}

// Finish a capture and transcribe. Returns the final transcript.
export function speechStopCapture(captureId: string): Promise<TranscriptResult> {
  return invoke<TranscriptResult>('speech_stop_capture', { captureId });
}

// Abort a capture: drop the audio, no transcript.
export function speechCancelCapture(captureId: string): Promise<void> {
  return invoke<void>('speech_cancel_capture', { captureId });
}

// Subscribe to engine lifecycle changes (provisioning -> ready, errors, etc).
export function onSpeechEngineState(handler: (state: EngineState) => void): Promise<UnlistenFn> {
  return listen<EngineState>('speech_engine_state', event => handler(event.payload));
}

// This preference belongs to the local device across pairings and app launches.
export interface SpeechDownloadSettings {
  automatic: boolean;
  bytes: number;
}
export function speechDownloadSettings(): Promise<SpeechDownloadSettings> {
  return invoke<SpeechDownloadSettings>('speech_download_settings');
}

export function speechSetAutoDownload(enabled: boolean, cancel = false): Promise<void> {
  return invoke<void>('speech_set_auto_download', { enabled, cancel });
}
