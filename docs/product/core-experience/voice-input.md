# Voice input

Use the microphone to dictate into a running session. On desktop, click to start and click again to finish, or hold and release. On a phone or tablet, tap the floating microphone in the bottom-right corner and tap Stop to finish. Dictation works with the keyboard closed. Escape or the cancel button discards the recording. A recording stops and is discarded after two minutes.

Turn off **Show microphone in sessions** in Settings > Voice input to hide the floating button on this device. On desktop the switch is under General > Voice input. The shortcut still works. Press Command+Shift+M on Mac or iPad, or Ctrl+Shift+M on Windows or Android, to start dictation in a running session. Press it again to stop and insert the text. On touch devices this shortcut requires a hardware keyboard. The transcript bar and cancel control stay visible while recording.

Reverie installs the model in the background on an unmetered connection when voice is enabled. On any device, Settings > Voice input shows download progress, retry, the automatic download switch and a local dictation test. On phones and tablets, Settings is available before pairing. A manual download uses the current connection. Cancelling disables automatic downloads on this device until you turn them back on.

If you select the microphone before installation finishes, a dialog shows progress. Dismiss it to keep working or select Start dictation once the model is ready. Finishing setup never starts a recording by itself.

The app asks for microphone access when you start a recording. The model runs locally on the device with the microphone. A paired computer receives the final text through the same terminal paste path used for typed clipboard text. Audio stays in memory on the recording device.

## Live preview

The terminal makes room for a two-line transcript bar while recording. The preview follows the most recent speech and can change as the model hears more context. Stop transcribes the whole recording and pastes once. Cancel discards it. Preview text never goes to the terminal or a paired computer.

The capture worker requests a preview after 1.2 seconds of audio, then at most twice a second as speech continues. Each pass uses at most the last eight seconds. Only one preview can be outstanding for a recording. Slow decodes reduce the update rate. A locally requested resize keeps dictation on the same attachment and defers paste until the new screen is painted.

## Where the text goes

- In a session, Reverie removes control characters and line breaks, then pastes the text into the original terminal. Review it in the CLI and press Enter yourself. A terminal can be running any interactive program, so check what has focus before dictating.
- Switching sessions, losing control, or cancelling during transcription invalidates the result. A remote terminal must have a live input binding for the same screen. Failed pastes are never retried automatically.
- [Dispatch](dispatch.md) uses the same microphone and decoder. Its transcript goes into the editable task field. Another surface cannot take over an active recording.

## Engine and platform adapters

`packages/reverie-speech` owns the model cache, microphone, resampling, and decoding. The crate has no workspace, terminal or Tauri dependency. The capture worker owns the microphone. A separate decoder worker verifies and loads the model and transcribes recordings. Recording can start before a cold decoder finishes loading. Mobile permission requests finish before the capture command enters the worker queue. The shared adapter in `apps/shared/speech.rs` sends readiness events to the windows and uses a per-recording channel for levels and interruptions. The same setup policy and network monitor in `apps/shared` serve desktop and mobile. The desktop app also offers a microphone picker. Dev builds log elapsed milliseconds and success for permission, microphone startup, model preparation and transcription in `speech-timings.log` in the app cache.

Every backend receives 16 kHz mono audio and runs Cohere Transcribe 2 Nano in verbatim mode without timestamps.

| Device | Runtime | Download |
| --- | --- | --- |
| Apple silicon Mac on macOS 14+, iPhone or iPad on iOS or iPadOS 17+ | FluidAudio 0.18.8 via a Swift bridge, Core ML q8 and v5 INT8 decoder | 455 MB |
| Windows x64 | transcribe.cpp 0.6 via Rust, GGUF Q8_0, CPU by default | 528 MB |
| Android arm64 | Same GGUF model and Rust adapter, portable CPU build | 528 MB |

Windows builds with the Vulkan SDK can enable the desktop Cargo feature `windows-vulkan`. This tries discrete Vulkan devices before the CPU. The standard build needs no Vulkan loader. The CPU adapter uses at most four threads.

Downloads use pinned model revisions and SHA-256 manifests under `src/asr`. Verified assets go into `speech/cohere-2-nano-q8-v1` under the app cache. On an interrupted transfer, the next attempt resumes from the last byte when the server supports ranges. A full response replaces the partial file. Reverie checks the size and SHA-256 of the entire file before installing it. An automatic download interrupted by a network failure can retry on reconnect or when a mobile app returns to the foreground. Other failures need a manual retry. Clearing the cache requires a new download. The old Parakeet cache is left alone. The mobile app releases the decoder on suspension and loads cached weights on demand.

## Checks

Run `cargo test -p reverie-speech --features asr` on a supported desktop. The ignored `interrupt_resume_verify_and_reopen` test interrupts an automatic download, resumes it and reopens a temporary cache. For `transcribe_speech`, set `NANO_WAV` to a 16 kHz mono signed 16-bit spoken WAV and optionally set `NANO_DIR` to the verified model directory. The test decodes twice without printing text.

For a device check, deny microphone access, then grant it and record a short sentence. Confirm that the level responds and the session receives one editable line. Cancel a second recording, switch sessions during transcription, and repeat on a paired terminal while the owner reclaims control. Check that no transcript appears after cancellation or handoff.
