import AVFoundation
import FluidAudio
import Foundation
#if os(iOS)
import UIKit
#endif

// Only background Rust threads wait. Swift tasks never block a cooperative thread.
private final class Reply<T: Sendable>: @unchecked Sendable {
    let done = DispatchSemaphore(value: 0)
    var value: T?
}

private func wait<T: Sendable>(_ body: @escaping @Sendable () async -> T) -> T {
    let reply = Reply<T>()
    Task.detached {
        reply.value = await body()
        reply.done.signal()
    }
    reply.done.wait()
    return reply.value!
}

private actor Nano {
    private let pipeline = CoherePipeline()
    private let models: CoherePipeline.LoadedModels

    init(directory: URL) async throws {
        models = try await CoherePipeline.loadModels(
            encoderDir: directory, decoderDir: directory, vocabDir: directory,
            model: .transcribe2Nano, decoderVariant: .v5Int8, wordTimestamps: false)
    }

    func transcribe(_ samples: [Float]) async throws -> String {
        try await pipeline.transcribeLong(
            audio: samples, models: models, language: nil, transcriptMode: .verbatim
        ).text
    }
}

@_cdecl("rv_nano_supported")
public func supported() -> Bool {
    let os = ProcessInfo.processInfo.operatingSystemVersion
    #if os(iOS)
    return os.majorVersion >= 17
    #else
    return os.majorVersion >= 14
    #endif
}

@_cdecl("rv_mic_status")
public func micStatus() -> Int32 {
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: return 1
    case .notDetermined: return 0
    default: return -1
    }
}

#if os(iOS)
// The permission sheet resigns active and can suspend the capture worker.
// Resolve the prompt before enqueueing Start. Never record in the background.
@_cdecl("rv_mic_authorize")
public func authorize() -> Int32 {
    return wait {
        if micStatus() == 0 {
            guard await AVCaptureDevice.requestAccess(for: .audio) else { return -1 }
        }
        guard micStatus() == 1 else { return -1 }
        for _ in 0..<100 {
            switch await MainActor.run(body: { UIApplication.shared.applicationState }) {
            case .active: return 1
            case .inactive: try? await Task.sleep(for: .milliseconds(20))
            default: return 0
            }
        }
        return 0
    }
}
#endif

@_cdecl("rv_mic_begin")
public func begin() -> Bool {
    #if !os(iOS)
    if micStatus() == 0 {
        guard wait({ await AVCaptureDevice.requestAccess(for: .audio) }) else { return false }
    }
    #endif
    guard micStatus() == 1 else { return false }
    #if os(iOS)
    do {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker])
        try session.setActive(true)
    } catch { return false }
    #endif
    return true
}

@_cdecl("rv_mic_end")
public func end() {
    #if os(iOS)
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    #endif
}

@_cdecl("rv_nano_load")
public func load(_ path: UnsafePointer<CChar>) -> UnsafeMutableRawPointer? {
    let directory = URL(fileURLWithPath: String(cString: path), isDirectory: true)
    let model = wait { try? await Nano(directory: directory) }
    return model.map { Unmanaged.passRetained($0).toOpaque() }
}

@_cdecl("rv_nano_drop")
public func unload(_ handle: UnsafeMutableRawPointer) {
    Unmanaged<Nano>.fromOpaque(handle).release()
}

@_cdecl("rv_nano_run")
public func run(_ handle: UnsafeMutableRawPointer, _ pcm: UnsafePointer<Float>, _ count: Int)
    -> UnsafeMutablePointer<CChar>? {
    let model = Unmanaged<Nano>.fromOpaque(handle).takeUnretainedValue()
    let samples = Array(UnsafeBufferPointer(start: pcm, count: count))
    let text = wait { try? await model.transcribe(samples) }
    return text.flatMap { strdup($0) }
}
