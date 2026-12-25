import FluidAudio
import Foundation

/// One loaded Nano model per process. Call from a serial speech worker.
public actor NanoProbe {
    private let pipeline = CoherePipeline()
    private let models: CoherePipeline.LoadedModels

    public init(directory: URL) async throws {
        models = try await CoherePipeline.loadModels(
            encoderDir: directory, decoderDir: directory, vocabDir: directory,
            model: .transcribe2Nano, decoderVariant: .v5Int8, wordTimestamps: false)
    }

    public func transcribe(_ mono16k: [Float]) async throws -> String {
        try await pipeline.transcribeLong(
            audio: mono16k, models: models, language: nil, transcriptMode: .verbatim
        ).text
    }
}
