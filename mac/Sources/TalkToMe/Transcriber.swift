import Foundation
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
    /// prompt, the same as the Windows app's initial_prompt.
    func transcribe(_ audio: [Float], model: String, hint: String, language: String) async throws -> String {
        let pipe = try await load(model)
        var prompt: [Int]? = nil
        let h = hint.trimmingCharacters(in: .whitespaces)
        if !h.isEmpty, let tok = pipe.tokenizer {
            let key = model + "\u{0}" + h
            if let p = prompts[key] {
                prompt = p
            } else {
                let p = tok.encode(text: " " + h).filter { $0 < tok.specialTokens.specialTokenBegin }
                prompts[key] = p
                prompt = p
            }
        }
        let options = DecodingOptions(
            verbose: false,
            task: .transcribe,
            language: language,
            temperature: 0,
            temperatureFallbackCount: 2,
            usePrefillPrompt: true,
            skipSpecialTokens: true,
            withoutTimestamps: true,
            promptTokens: prompt,
            chunkingStrategy: audio.count > 30 * 16_000 ? .vad : nil
        )
        let results = try await pipe.transcribe(audioArray: audio, decodeOptions: options)
        let text = results.map(\.text).joined(separator: " ")
            .replacingOccurrences(of: "[BLANK_AUDIO]", with: "")
        return text.split(whereSeparator: { $0 == " " || $0 == "\n" }).joined(separator: " ")
    }
}
