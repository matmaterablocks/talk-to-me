import AppKit
import AVFoundation
import TalkToMeCore

// `TalkToMe --self-test <audio file> [model]`: transcribe a recording and print the text and timings, then quit.
// GitHub Actions uses it to check each build really turns speech into text on a Mac.
let args = CommandLine.arguments
if args.count >= 3 && args[1] == "--self-test" {
    let path = args[2]
    let model = args.count >= 4 ? args[3] : "openai_whisper-tiny.en"
    Task.detached {
        do {
            let audio = try loadAudio(path)
            let t = Transcriber()
            let t0 = Date()
            try await t.load(model)
            let t1 = Date()
            var raw = ""
            var times: [Double] = []
            for _ in 0..<3 {  // the first run warms up; the later ones show the real speed
                let s = Date()
                raw = try await t.transcribe(audio, model: model, hint: "Claude, Anthropic", language: "en")
                times.append(Date().timeIntervalSince(s))
            }
            let out = TextPipeline.process(raw, TextOptions(), fix: { $0 })
            print("SELFTEST model=\(model) audio=\(String(format: "%.1f", Double(audio.count) / 16000)) s "
                  + "load=\(String(format: "%.1f", t1.timeIntervalSince(t0))) s "
                  + "transcribe=\(times.map { String(format: "%.2f", $0) }.joined(separator: "/")) s")
            print("SELFTEST raw: \(raw)")
            print("SELFTEST text: \(out.text)")
            exit(raw.isEmpty ? 2 : 0)
        } catch {
            print("SELFTEST failed: \(error)")
            exit(1)
        }
    }
    dispatchMain()
}

// `TalkToMe --self-test-long <audio file> [model]`: a long take the way the app handles it while you talk: fed in
// a quarter second at a time, cut into pieces at pauses (each transcribed with the earlier words as its prompt),
// then the rest, as when you let go. Also checks that a live preview pass stops when it's called off.
if args.count >= 3 && args[1] == "--self-test-long" {
    let path = args[2]
    let model = args.count >= 4 ? args[3] : "openai_whisper-tiny.en"
    Task.detached {
        do {
            let audio = try loadAudio(path)
            let t = Transcriber()
            try await t.load(model)
            _ = try await t.transcribe(Array(audio.prefix(16_000 * 3)), model: model, hint: "", language: "en")  // warm up
            var parts: [String] = []
            var committed = 0
            var now = 0
            while now < audio.count {
                now = min(now + 4_000, audio.count)
                if let cut = LongTake.findCut(audio[committed..<now]) {
                    let piece = Array(audio[committed..<(committed + cut)])
                    committed += cut
                    let s = Date()
                    let text = try await t.transcribe(piece, model: model, hint: "Claude, Anthropic",
                                                      earlier: LongTake.context(parts), language: "en")
                    parts.append(text)
                    print(String(format: "SELFTEST piece %d: %.1f s of audio at %.1f s -> %.2f s: %@", parts.count,
                                 Double(piece.count) / 16000, Double(now) / 16000, Date().timeIntervalSince(s), text))
                }
            }
            let s = Date()
            let last = try await t.transcribe(Array(audio[committed...]), model: model, hint: "Claude, Anthropic",
                                              earlier: LongTake.context(parts), language: "en")
            let afterRelease = Date().timeIntervalSince(s)
            let all = (parts + [last]).filter { !$0.isEmpty }.joined(separator: " ")
            let s2 = Date()
            let onePass = try await t.transcribe(audio, model: model, hint: "Claude, Anthropic", language: "en")
            let onePassTime = Date().timeIntervalSince(s2)
            print(String(format: "SELFTEST long: %.1f s audio, %d early pieces; after release %.2f s (one pass: %.2f s)",
                         Double(audio.count) / 16000, parts.count, afterRelease, onePassTime))
            print("SELFTEST in pieces: \(all)")
            print("SELFTEST one pass:  \(onePass)")
            // A preview called off at once must come back without decoding the whole thing.
            let stop = StopFlag()
            stop.set()
            let s3 = Date()
            _ = try? await t.transcribe(Array(audio.suffix(16_000 * 15)), model: model, hint: "", language: "en", stop: stop)
            print(String(format: "SELFTEST stopped preview returned in %.2f s", Date().timeIntervalSince(s3)))
            exit(parts.isEmpty || all.isEmpty ? 2 : 0)
        } catch {
            print("SELFTEST failed: \(error)")
            exit(1)
        }
    }
    dispatchMain()
}

/// Any audio file macOS can read, as 16 kHz mono Float.
func loadAudio(_ path: String) throws -> [Float] {
    let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
    let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000, channels: 1, interleaved: false)!
    guard let conv = AVAudioConverter(from: file.processingFormat, to: target),
          let inBuf = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length))
    else { throw NSError(domain: "TalkToMe", code: 2) }
    try file.read(into: inBuf)
    let cap = AVAudioFrameCount(Double(inBuf.frameLength) * 16_000 / file.processingFormat.sampleRate + 1024)
    guard let out = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: cap) else { throw NSError(domain: "TalkToMe", code: 3) }
    var fed = false
    var err: NSError?
    conv.convert(to: out, error: &err) { _, status in
        if fed {
            status.pointee = .endOfStream
            return nil
        }
        fed = true
        status.pointee = .haveData
        return inBuf
    }
    if let err { throw err }
    return Array(UnsafeBufferPointer(start: out.floatChannelData![0], count: Int(out.frameLength)))
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    let delegate = AppDelegate()
    app.delegate = delegate
    app.setActivationPolicy(.accessory)  // menu bar only, no Dock icon
    app.run()
    _ = delegate
}
