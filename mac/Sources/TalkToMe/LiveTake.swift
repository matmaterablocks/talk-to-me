import Foundation
import TalkToMeCore

/// What runs while a take is still going (a port of the Windows app's long-take loop):
///  - Long takes are transcribed in pieces while you talk: once 20 s are waiting, up to the next pause (or
///    wherever it is at 27 s). Each pass costs about the same, so only the last piece is left when you let go.
///    Earlier pieces go to Whisper as its prompt, so the next piece carries on from them.
///  - Live preview: after `previewAfter` seconds, a quick Fast pass about once a second on what hasn't been sent
///    yet (at most the last 15 s), shown after the pieces already done. Rough, shown only, never pasted, never
///    written down. A preview still running when you let go is called off, so it doesn't slow the paste.
/// Short takes never get here: nothing happens before 20 s.
final class LiveTake: @unchecked Sendable {
    struct Options {
        var pieceModel: @Sendable () async -> String  // Fast, or Accurate once it's loaded (in Accurate mode)
        var fastModel: String
        var hint: String
        var language: String
        var preview: Bool
        var previewAfter: Double
    }

    private let recorder: Recorder
    private let transcriber: Transcriber
    private let options: Options
    private let started = Date()
    private let stopFlag = StopFlag()   // you let go: no new passes; a preview in flight stops decoding
    private var task: Task<(parts: [String], committed: Int), Never>?
    /// Called on the main thread with (the last few words for the pill, everything heard so far).
    var onPreview: (@MainActor (String, String) -> Void)?

    init(recorder: Recorder, transcriber: Transcriber, options: Options) {
        self.recorder = recorder
        self.transcriber = transcriber
        self.options = options
    }

    func start() {
        task = Task.detached(priority: .userInitiated) { [self] in await run() }
    }

    /// You let go (or cancelled): start nothing new, and call off a preview pass in flight.
    func stop() { stopFlag.set() }

    /// The pieces transcribed while you talked, and where the audio not sent yet starts. Waits for a piece pass
    /// in flight (its words are needed anyway).
    func result() async -> (parts: [String], committed: Int) {
        stop()
        return await task?.value ?? ([], 0)
    }

    private func run() async -> (parts: [String], committed: Int) {
        var parts: [String] = []
        var committed = 0
        var lastPreview = Date.distantPast
        while !stopFlag.isSet {
            try? await Task.sleep(nanoseconds: 250_000_000)
            if stopFlag.isSet { break }
            let pending = recorder.segment(from: committed)
            if let cut = LongTake.findCut(pending) {
                let piece = Array(pending[..<cut])
                committed += cut
                guard AudioMath.peak(piece) >= 0.01 else { continue }
                let model = await options.pieceModel()
                let t = Date()
                do {
                    let text = try await transcriber.transcribe(piece, model: model, hint: options.hint,
                                                                earlier: LongTake.context(parts),
                                                                language: options.language)
                    if !text.isEmpty { parts.append(text) }
                    Log.info(String(format: "Early piece %.1f s -> %.2f s (%@)",
                                    Double(piece.count) / Double(AudioMath.sampleRate), Date().timeIntervalSince(t), model))
                } catch {
                    Log.warn("Early piece failed: \(error.localizedDescription)")
                }
            } else if options.preview, Date().timeIntervalSince(started) >= options.previewAfter,
                      Date().timeIntervalSince(lastPreview) >= 1 {
                lastPreview = Date()
                let tail = recorder.recent(from: committed, seconds: 15)
                guard tail.count >= AudioMath.sampleRate / 2, AudioMath.peak(tail) >= 0.01 else { continue }
                guard let heard = try? await transcriber.transcribe(tail, model: options.fastModel, hint: "",
                                                                    earlier: LongTake.context(parts),
                                                                    language: options.language, stop: stopFlag),
                      !stopFlag.isSet else { continue }
                let all = (parts + [heard]).joined(separator: " ").trimmingCharacters(in: .whitespaces)
                if all.isEmpty { continue }
                let line = LongTake.lastWords(all)
                if let show = onPreview {
                    await MainActor.run { if !self.stopFlag.isSet { show(line, all) } }
                }
            }
        }
        return (parts, committed)
    }
}
