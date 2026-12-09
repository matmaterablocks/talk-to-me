import Foundation
import TalkToMeCore
import WhisperKit

/// Speech to text with WhisperKit: Whisper running on Apple's Neural Engine and GPU through Core ML.
/// Models download once (from Hugging Face, argmaxinc/whisperkit-coreml) into
/// ~/Library/Application Support/TalkToMe/models; after that everything runs on this Mac, offline.
actor Transcriber {
    private var pipes: [String: WhisperKit] = [:]
    private var loading: [String: Task<WhisperKit, Error>] = [:]
    private var prompts: [String: [Int]] = [:]

    func isLoaded(_ name: String) -> Bool { pipes[name] != nil }

    /// Where a model was saved, once fully downloaded. Lets later starts skip the network entirely.
    nonisolated static func marker(_ name: String) -> URL {
        Paths.models.appendingPathComponent("\(name).ready")
    }

    nonisolated static func localFolder(_ name: String) -> URL? {
        guard let path = try? String(contentsOf: marker(name), encoding: .utf8) else { return nil }
        let url = URL(fileURLWithPath: path.trimmingCharacters(in: .whitespacesAndNewlines))
        let files = (try? FileManager.default.contentsOfDirectory(atPath: url.path)) ?? []
        return files.contains(where: { $0.hasSuffix(".mlmodelc") }) ? url : nil
    }

    nonisolated static func isDownloaded(_ name: String) -> Bool { localFolder(name) != nil }

    @discardableResult
    func load(_ name: String, progress: (@Sendable (Double) -> Void)? = nil) async throws -> WhisperKit {
        if let p = pipes[name] { return p }
        if let t = loading[name] { return try await t.value }
        let t = Task { try await Self.make(name, progress: progress) }
        loading[name] = t
        defer { loading[name] = nil }
        let p = try await t.value
        pipes[name] = p
        return p
    }

    func unload(_ name: String) {
        pipes[name] = nil
    }

    private static func make(_ name: String, progress: (@Sendable (Double) -> Void)?) async throws -> WhisperKit {
        let t0 = Date()
        var folder = localFolder(name)
        if folder == nil {
            try FileManager.default.createDirectory(at: Paths.models, withIntermediateDirectories: true)
            Log.info("Downloading speech model \(name)")
            let url = try await WhisperKit.download(variant: name, downloadBase: Paths.models,
                                                    progressCallback: { p in progress?(p.fractionCompleted) })
            try url.path.write(to: marker(name), atomically: true, encoding: .utf8)
            folder = url
            Log.info(String(format: "Downloaded %@ in %.0f s", name, Date().timeIntervalSince(t0)))
        }
        progress?(1)
        // The first load on a Mac makes Core ML "specialize" the model for this chip, which can take a minute or
        // two for the big model; later loads take about a second.
        let config = WhisperKitConfig(model: name, modelFolder: folder!.path, verbose: false, prewarm: false,
                                      load: true, download: false)
        let pipe = try await WhisperKit(config)
        Log.info(String(format: "Loaded %@ in %.1f s", name, Date().timeIntervalSince(t0)))
        return pipe
    }

    /// Whisper's words for 16 kHz mono audio. `hint` is the word list (names and jargon), given to Whisper as a
    /// prompt, the same as the Windows app's initial_prompt. `earlier` is what this take said before this piece
    /// (long takes are transcribed in pieces while you talk), so the piece carries on from it.
    /// `stop`: a live preview pass that can be called off when you let go.
    func transcribe(_ audio: [Float], model: String, hint: String, earlier: String = "", language: String,
                    stop: StopFlag? = nil) async throws -> String {
        let pipe = try await load(model)
        await acquire()
        defer { release() }
        let seconds = Double(audio.count) / Double(AudioMath.sampleRate)
        let prompt = promptTokens(pipe, model: model, hint: hint, earlier: earlier, seconds: seconds)
        let text = try await pass(pipe, audio, language: language, prompt: prompt, temperature: 0, stop: stop)
        // Whisper sometimes gets stuck repeating a phrase ("I have to. I have to. ..."). Only then (checking costs
        // well under a millisecond): one more pass, sampling a little and without the prompt, which can feed the
        // loop. If that loops too, keep the first copy of the phrase. Previews just drop the repeats.
        guard LongTake.repeatRun(text) != nil else { return text }
        if stop != nil { return LongTake.collapseRepeats(text) }
        let retry = (try? await pass(pipe, audio, language: language, prompt: nil, temperature: 0.2, stop: nil)) ?? ""
        let fixed = !retry.isEmpty && LongTake.repeatRun(retry) == nil
        Log.info(String(format: "Repeat loop in a %.1f s pass: %@", seconds, fixed ? "retry fixed it" : "repeats removed"))
        return fixed ? retry : LongTake.collapseRepeats(text)
    }

    // One pass at a time: a long take's early pieces and previews run while you talk, and could otherwise meet
    // the previous take's last pass. (The actor alone doesn't do this: it lets other calls in while one waits.)
    private var busy = false
    private var waiting: [CheckedContinuation<Void, Never>] = []

    private func acquire() async {
        if !busy {
            busy = true
            return
        }
        await withCheckedContinuation { waiting.append($0) }  // handed over by release(), still busy
    }

    private func release() {
        if waiting.isEmpty { busy = false } else { waiting.removeFirst().resume() }
    }

    private func pass(_ pipe: WhisperKit, _ audio: [Float], language: String, prompt: [Int]?, temperature: Float,
                      stop: StopFlag?) async throws -> String {
        let options = DecodingOptions(
            verbose: false,
            task: .transcribe,
            language: language,
            temperature: temperature,
            temperatureFallbackCount: 2,
            usePrefillPrompt: true,
            skipSpecialTokens: true,
            withoutTimestamps: true,
            promptTokens: prompt,
            chunkingStrategy: audio.count > 30 * 16_000 ? .vad : nil
        )
        var callback: TranscriptionCallback? = nil
        if let stop { callback = { _ in stop.isSet ? false : nil } }  // false = stop decoding
        let results = try await pipe.transcribe(audioArray: audio, decodeOptions: options, callback: callback)
        let text = results.map(\.text).joined(separator: " ")
            .replacingOccurrences(of: "[BLANK_AUDIO]", with: "")
        return text.split(whereSeparator: { $0 == " " || $0 == "\n" }).joined(separator: " ")
    }

    /// The word list's tokens (kept per model), then the end of what this take said so far, trimmed so a long
    /// piece still has room for its own words (see LongTake.promptBudget).
    private func promptTokens(_ pipe: WhisperKit, model: String, hint: String, earlier: String,
                              seconds: Double) -> [Int]? {
        guard let tok = pipe.tokenizer else { return nil }
        let encode = { (text: String) -> [Int] in
            tok.encode(text: " " + text).filter { $0 < tok.specialTokens.specialTokenBegin }
        }
        let h = hint.trimmingCharacters(in: .whitespaces)
        let e = earlier.trimmingCharacters(in: .whitespacesAndNewlines)
        var hintTokens: [Int] = []
        if !h.isEmpty {
            // "Claude, Anthropic. so far..." when there are earlier words, like the Windows app.
            let text = e.isEmpty || h.hasSuffix(".") ? h : h + "."
            let key = model + "\u{0}" + text
            if let p = prompts[key] {
                hintTokens = p
            } else {
                hintTokens = encode(text)
                prompts[key] = hintTokens
            }
        }
        let earlierTokens = e.isEmpty ? [] : encode(e)
        let keep = LongTake.promptBudget(seconds: seconds, hint: hintTokens.count, earlier: earlierTokens.count)
        let prompt = Array(hintTokens.prefix(keep.hint)) + Array(earlierTokens.suffix(keep.earlier))
        return prompt.isEmpty ? nil : prompt
    }
}

/// Set from the main thread when you let go, read by WhisperKit's decoding callback.
final class StopFlag: @unchecked Sendable {
    private let lock = NSLock()
    private var value = false
    var isSet: Bool { lock.lock(); defer { lock.unlock() }; return value }
    func set() { lock.lock(); value = true; lock.unlock() }
}
