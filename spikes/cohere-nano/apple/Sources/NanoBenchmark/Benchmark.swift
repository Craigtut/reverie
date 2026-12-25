// Command-line benchmark for the same mono PCM WAV recordings as the Rust probe.
import AVFoundation
import Foundation
import NanoProbe

func samples(_ path: String) throws -> [Float] {
    let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
    let format = file.processingFormat
    guard format.sampleRate == 16000, format.channelCount == 1, file.length > 80_000,
        let size = AVAudioFrameCount(exactly: file.length),
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: size)
    else { throw CocoaError(.fileReadCorruptFile) }
    try file.read(into: buffer)
    guard buffer.frameLength == size, let data = buffer.floatChannelData else {
        throw CocoaError(.fileReadCorruptFile)
    }
    return Array(UnsafeBufferPointer(start: data[0], count: Int(size)))
}

@main
struct Benchmark {
    static func main() async throws {
        let args = CommandLine.arguments
        guard args.count >= 3 else {
            print("Usage: benchmark model-directory clip.wav [...]")
            throw CocoaError(.fileReadNoSuchFile)
        }
        let clips = try args.dropFirst(2).map(samples)
        let start = DispatchTime.now().uptimeNanoseconds
        let model = try await NanoProbe(directory: URL(fileURLWithPath: args[1]))
        print("loaded", (DispatchTime.now().uptimeNanoseconds - start) / 1_000_000)
        for cycle in 0...5 {
            for (index, clip) in clips.enumerated() {
                for (kind, audio) in [("short", Array(clip.prefix(80_000))), ("full", clip)] {
                    let begin = DispatchTime.now().uptimeNanoseconds
                    let text = try await model.transcribe(audio)
                    let micros = (DispatchTime.now().uptimeNanoseconds - begin) / 1000
                    let words = text.split(whereSeparator: { $0.isWhitespace }).count
                    guard words > 0 else { throw CocoaError(.fileReadCorruptFile) }
                    print("result", cycle, index, kind, micros, words)
                }
            }
        }
    }
}
