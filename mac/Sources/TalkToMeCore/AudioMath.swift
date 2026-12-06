import Foundation

public enum AudioMath {
    public static let sampleRate = 16_000

    static func percentile(_ sorted: [Float], _ p: Double) -> Float {
        // numpy's default (linear interpolation).
        if sorted.isEmpty { return 0 }
        let pos = p / 100 * Double(sorted.count - 1)
        let lo = Int(pos.rounded(.down)), hi = min(lo + 1, sorted.count - 1)
        let frac = Float(pos - Double(lo))
        return sorted[lo] + (sorted[hi] - sorted[lo]) * frac
    }

    /// Same as quiet_at_release in talktome.py: true if the last ~90 ms of audio is as quiet as the pauses in
    /// this take, so you'd finished talking before you let go and the release tail can be skipped.
    public static func quietAtRelease(_ audio0: [Float]) -> Bool {
        let block = sampleRate * 30 / 1000
        let audio = audio0.suffix(sampleRate * 20)
        let n = audio.count / block
        if n < 12 { return false }  // too short to tell: keep the tail
        let base = audio.startIndex + audio.count - n * block
        var rms = [Float](repeating: 0, count: n)
        for i in 0..<n {
            var s: Float = 0
            for j in 0..<block {
                let v = audio[base + i * block + j]
                s += v * v
            }
            rms[i] = (s / Float(block)).squareRoot()
        }
        let sorted = rms.sorted()
        let floor = percentile(sorted, 10), loud = percentile(sorted, 90)
        if loud < 4 * floor { return false }  // no clear speech vs. silence: keep the tail
        let threshold = max(3 * floor, floor + 0.12 * (loud - floor))
        return rms.suffix(3).allSatisfy { $0 < threshold }
    }

    public static func peak(_ audio: [Float]) -> Float {
        audio.reduce(0) { max($0, abs($1)) }
    }
}
