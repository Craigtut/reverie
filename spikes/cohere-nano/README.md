# Cohere Transcribe 2 Nano for session dictation

Research spike, 21 December 2026. Everything here runs outside the application workspaces. It reads public WAV fixtures. It has no microphone, clipboard, terminal or device-link access.

## Recommendation

Use one [Nano model family](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) with two inference libraries. Start with automatic language detection, verbatim text, no word timestamps and 16 kHz mono audio. Keep capture identity, cancellation, model provisioning and transcript delivery in Rust. Run one inference at a time per loaded engine. Each device transcribes locally and only the final text enters the existing paste path. Model conversions and different kernels can change the text. An identical checkpoint does not guarantee identical output.

- Mac, iPhone and iPad can share the Swift adapter in this directory. Use [FluidAudio 0.18.8](https://github.com/FluidInference/FluidAudio/releases/tag/v0.18.8) through a narrow local bridge. Our current Rust bridge pins 0.14.1 and has no Nano API. Replace or upgrade that bridge before integrating. Avoid linking two versions of FluidAudio. Guard voice on iOS 17+ without raising the viewer's iOS 16 minimum. The mobile dependency rule in [mobile apps](../../docs/technical/mobile-apps.md) needs a scoped update for viewer-local voice before integration.
- Windows and Android can share the [transcribe-cpp Rust API](https://github.com/handy-computer/transcribe.cpp/tree/v0.6.0/bindings/rust/transcribe-cpp) and GGUF weights. Rust owns the session and calls native C++ and ggml. No Sherpa or ONNX Runtime dependency. Start with Q8_0 on both for parity. Try Q4_K_M first on low-memory phones and CPU-only PCs if prompt accuracy holds up.
- On Windows, include CPU support and use Vulkan on tested discrete GPUs. Keep CUDA optional. On this machine its advantage over Vulkan was small relative to the packaging cost. An integrated GPU lost to the CPU. Use an explicit device choice and measure warm performance before preferring a GPU.
- On Android, start with four CPU threads. Test the portable build and a separate ARM dot-product build on compatible phones. For longer prompts, process completed phrases at pauses while recording and keep the unresolved tail for release. Measure lost context at boundaries before making that the default.

## Measurements

All desktop rows use the same [three public English recordings](https://github.com/FluidInference/FluidAudio/tree/v0.18.8/Tests/FluidAudioTests/ASR/Parakeet/SlidingWindow/Fixtures), 16.9 to 21.4 seconds long, and their first five seconds. Each cell shows median / maximum warm milliseconds, 15 measurements per cell after excluding one cycle. Timings cover an in-memory call through final text. File I/O, model load, capture, transport and paste are excluded. These tests check nonempty results and word counts. They do not score accuracy.

| Platform and execution path | Weights | First five seconds | Full recordings |
|---|---|---:|---:|
| Windows, discrete CUDA, 4 threads | Q8_0 | 28 / 35 | 75 / 80 |
| Windows, discrete CUDA, 4 threads | Q4_K_M | 28 / 33 | 74 / 79 |
| Windows, discrete Vulkan, 4 threads | Q8_0 | 34 / 41 | 103 / 116 |
| Windows, discrete Vulkan, 4 threads | Q4_K_M | 35 / 56 | 96 / 137 |
| Windows, integrated Vulkan, 4 threads | Q8_0 | 221 / 250 | 909 / 991 |
| Windows, CPU, 8 threads | Q8_0 | 129 / 153 | 509 / 590 |
| Windows, CPU, 8 threads | Q4_K_M | 96 / 110 | 384 / 441 |
| Windows, CPU, 4 threads | Q8_0 | 146 / 178 | 640 / 697 |
| Mac, FluidAudio Core ML | q8 v5 INT8 | 95 / 115 | 236 / 242 |

The first discrete Vulkan Q8_0 five-second inference took 3.54 seconds. A later process on the same GPU took 72 ms on its first clip. Core ML model preparation took 16.26 seconds on the first launch of the packaged benchmark and 157 ms on a cached launch. Finish setup and warm the engine before showing a ready microphone. Avoid a large automatic mobile download.

The Windows runs used the [0.6.0 release DLLs](https://github.com/handy-computer/transcribe.cpp/releases/tag/v0.6.0), the matching Rust bindings with Windows raw DLL imports in a disposable build, and explicit device selection. The CPU/Vulkan package supplied the CPU and discrete Vulkan rows. The CUDA package supplied the other Windows rows. The initial CUDA device query failed until the CUDA 12 runtime and cuBLAS DLLs were provided. The two successful sets of executable runs logged exit 0 for the rows above. Both outer jobs remained active after the last result and were cancelled. There is no passing job receipt. A source build needs CMake, a C++ compiler and the SDK for each selected GPU feature.

## Mobile evidence and limits

Both Apple targets compiled and linked for arm64, including the device iOS 17 target. Inference ran on macOS only. No app was installed. [FluidAudio's A14 report](https://github.com/FluidInference/FluidAudio/blob/v0.18.8/Documentation/ASR/Cohere.md) gives a reason to compare the older v4 decoder on older iPhones before standardizing on v5.

Both Android API 26 ARM64 probes linked, with the baseline ELF depending only on Android system libraries. Android execution remains unverified. In an independent [Pixel 6a comparison](https://github.com/maxwhipw/marmalade-stt-android/blob/main/docs/benchmarks/2026-12-cohere-transcribe-2.md), four-thread transcribe.cpp Nano Q8_0 took 0.14 seconds per second of audio at 665 MB peak. Q4_K_M took 0.16 at 481 MB. These are throughput ratios from a shell test. A [451 MB LiteRT conversion](https://huggingface.co/litert-community/cohere-transcribe-2.0-nano) ran 108 seconds in 11.7 to 11.9 seconds on a newer Galaxy S26, but is English-only. The devices and workloads differ. No evidence here establishes the fastest implementation across Android phones.

Measure cold setup, repeated warm releases, peak memory and thermal throttling on a midrange phone and tablet. Compare one, two and four threads and Q8 against Q4. Check corrections, proper names, negations, filenames and flags on the same recordings before adopting a lower precision. Test silent input and prompts longer than 35 seconds. Keep Parakeet available for comparison and check language coverage before replacing Dispatch.

## Rust alternatives checked

| Candidate | Finding |
|---|---|
| [parakeet-rs 0.5](https://crates.io/crates/parakeet-rs) | Has a Cohere feature with ONNX Runtime and a Rust Burn option. The documented fp32 Nano export is about 1.8 GB in memory. Revisit when a smaller Burn path is demonstrated. |
| [cohearme 0.2.2](https://crates.io/crates/cohearme) | Pure Rust AVX2 implementation. Documents Linux x86-64 and English only. |
| [Second State](https://github.com/second-state/cohere_transcribe_rs) | Rust with MLX or libtorch. The published target matrix lacks Windows and Android. |
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/pull/4481) | Nano support merged after 2.0.4. An alternative if the GGUF path fails a device or quality check. |

## Reproduction

Keep model files outside the checkout. Use [Handy's Nano GGUF](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf) Q8_0 (528 MB) or Q4_K_M (335 MB). The [upstream evaluation](https://github.com/handy-computer/transcribe.cpp/blob/v0.6.0/docs/models/cohere-transcribe-2.0-nano.md) covers more languages for Q8_0. For Apple, use the [q8 Core ML files](https://huggingface.co/FluidInference/cohere-transcribe-2.0-nano-coreml/tree/e7abe35295a4d6e7cea3d8c81655f7223f10b31f/q8) for encoder v3, cross KV, v5 INT8 decoder and vocab.json (454 MB total).

From the repository root on a Mac with Xcode and Swift 6.2+, set MODEL_DIR to that local q8 folder. The Swift package checkout includes the WAV files.

```sh
swift build --package-path spikes/cohere-nano/apple --scratch-path "$PWD/target/nano-mac" -c release
fixtures="$PWD/target/nano-mac/checkouts/FluidAudio/Tests/FluidAudioTests/ASR/Parakeet/SlidingWindow/Fixtures"
target/nano-mac/out/Products/Release/NanoBenchmark "$MODEL_DIR" "$fixtures"/0*.wav
swift build --package-path spikes/cohere-nano/apple --scratch-path "$PWD/target/nano-ios" \
  --triple arm64-apple-ios17.0 --sdk "$(xcrun --sdk iphoneos --show-sdk-path)" -c release
```

Build the standalone Rust executable on Windows. Add `--features vulkan` or `--features cuda` with the matching SDK. Run without arguments to list devices, then use the exact name printed by the executable. The example assumes the current folder contains the model and recordings named below.

```powershell
cargo build --locked --release --manifest-path spikes/cohere-nano/Cargo.toml
$probe = 'spikes/cohere-nano/target/release/nano-probe.exe'
& $probe
& $probe nano.gguf CPU 8 01-validation-request-21.4s.wav 02-release-readiness-19.8s.wav 03-diff-explanation-16.9s.wav
```

Cross-compile from macOS with the Android NDK and the Rust aarch64-linux-android target. The linker script adapts 0.6.0's Linux library names for Bionic and static libc++. Never distribute the specialized executable as the baseline. Only use it on CPUs verified to support ARMv8.2-A with dot product and FP16.

```sh
node scripts/mobile-env.mjs bash spikes/cohere-nano/build-android.sh
NANO_ARM_DOTPROD=1 node scripts/mobile-env.mjs bash spikes/cohere-nano/build-android.sh
```

Both benchmarks print load milliseconds and rows of `result cycle clip short|full microseconds word_count`. Cycle 0 is warm-up. The fixtures must be mono signed 16-bit PCM at 16 kHz, longer than five seconds. Supply only non-silent speech to these latency probes.
