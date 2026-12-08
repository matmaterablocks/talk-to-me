import AVFoundation
import TalkToMeCore

/// The microphone, converted to what Whisper wants (16 kHz mono Float).
/// By default the mic only runs while you talk (plus a few seconds after, so quick back-to-back dictations
/// start instantly), so macOS's orange microphone dot means exactly "Talk To Me is listening".
/// With "Catch first words" on, the mic stays open and the last moment before you press is kept (pre-roll).
final class Recorder {
    private let engine = AVAudioEngine()
    private var converter: AVAudioConverter?
    private let outFormat = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Double(AudioMath.sampleRate),
                                          channels: 1, interleaved: false)!
    private let lock = NSLock()
    private var ring: [Float] = []
    private var take: [Float] = []
    private var recording = false
    private var idleStop: DispatchWorkItem?
    private(set) var running = false
    var keepReady = false {
        didSet {
            if keepReady {
                try? startEngine()
            } else {
                scheduleIdleStop()
            }
        }
    }
    var prerollSamples = AudioMath.sampleRate * 400 / 1000

    init() {
        NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine,
                                               queue: .main) { [weak self] _ in
            // A mic was plugged in or removed: start again on the new default input.
            guard let self, self.running else { return }
            Log.info("Audio device changed; restarting the microphone")
            self.stopEngine()
            try? self.startEngine()
        }
    }

    func startEngine() throws {
        if running { return }
        let input = engine.inputNode
        let inFormat = input.outputFormat(forBus: 0)
        guard inFormat.sampleRate > 0, inFormat.channelCount > 0 else {
            throw NSError(domain: "TalkToMe", code: 1, userInfo: [NSLocalizedDescriptionKey: "No microphone found"])
        }
        converter = AVAudioConverter(from: inFormat, to: outFormat)
        input.removeTap(onBus: 0)
        input.installTap(onBus: 0, bufferSize: 1024, format: inFormat) { [weak self] buf, _ in self?.feed(buf) }
        engine.prepare()
        try engine.start()
        running = true
    }

    func stopEngine() {
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        running = false
        lock.lock(); ring.removeAll(); lock.unlock()
    }

    private func scheduleIdleStop() {
        idleStop?.cancel()
        guard !keepReady else { return }
        let w = DispatchWorkItem { [weak self] in
            guard let self, !self.keepReady, !self.isRecording else { return }
            self.stopEngine()
        }
        idleStop = w
        DispatchQueue.main.asyncAfter(deadline: .now() + 4, execute: w)
    }

    var isRecording: Bool { lock.lock(); defer { lock.unlock() }; return recording }

    private func feed(_ buf: AVAudioPCMBuffer) {
        guard let conv = converter else { return }
        let ratio = outFormat.sampleRate / buf.format.sampleRate
        let cap = AVAudioFrameCount(Double(buf.frameLength) * ratio + 64)
        guard let out = AVAudioPCMBuffer(pcmFormat: outFormat, frameCapacity: cap) else { return }
        var fed = false
        var err: NSError?
        conv.convert(to: out, error: &err) { _, status in
            if fed {
                status.pointee = .noDataNow
                return nil
            }
            fed = true
            status.pointee = .haveData
            return buf
        }
        guard err == nil, let ch = out.floatChannelData, out.frameLength > 0 else { return }
        let samples = Array(UnsafeBufferPointer(start: ch[0], count: Int(out.frameLength)))
        lock.lock()
        if recording { take.append(contentsOf: samples) }
        if keepReady {
            ring.append(contentsOf: samples)
            if ring.count > AudioMath.sampleRate { ring.removeFirst(ring.count - AudioMath.sampleRate) }
        }
        lock.unlock()
    }

    /// Start a take (key down).
    func begin() throws {
        idleStop?.cancel()
        lock.lock()
        take = keepReady ? Array(ring.suffix(prerollSamples)) : []
        recording = true
        lock.unlock()
        if !running {
            do { try startEngine() } catch {
                lock.lock(); recording = false; lock.unlock()
                throw error
            }
        }
    }

    func snapshot() -> [Float] {
        lock.lock(); defer { lock.unlock() }
        return take
    }

    /// The take from position `from` up to `to` (or what's been heard so far), while it's still going.
    func segment(from: Int, to: Int? = nil) -> [Float] {
        lock.lock(); defer { lock.unlock() }
        let end = min(to ?? take.count, take.count)
        return Array(take[min(from, end)..<end])
    }

    /// The last `seconds` of the take, not earlier than position `from`.
    func recent(from: Int, seconds: Double) -> [Float] {
        lock.lock(); defer { lock.unlock() }
        let start = max(from, take.count - Int(seconds * Double(AudioMath.sampleRate)))
        return Array(take[min(start, take.count)...])
    }

    /// End the take and return its audio.
    func end() -> [Float] {
        lock.lock()
        recording = false
        let a = take
        take = []
        lock.unlock()
        DispatchQueue.main.async { self.scheduleIdleStop() }
        return a
    }

    static var permission: AVAuthorizationStatus { AVCaptureDevice.authorizationStatus(for: .audio) }

    static func requestPermission(_ done: @escaping (Bool) -> Void) {
        AVCaptureDevice.requestAccess(for: .audio) { ok in DispatchQueue.main.async { done(ok) } }
    }
}
