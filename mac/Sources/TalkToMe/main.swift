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
