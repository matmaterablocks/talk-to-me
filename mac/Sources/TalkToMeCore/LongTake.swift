import Foundation

/// Long takes and Whisper's repeat loops: the plain-Swift parts, ported from the Windows app (rust/src/audio.rs,
/// stt.rs, main.rs) so both apps cut, prompt and clean up the same way.
public enum LongTake {
    // ------------------------------------------------------------ Transcribing while you talk

    /// Where to cut the audio not sent yet (`pending`, 16 kHz) for a pass while you keep talking. nil until 20 s
    /// are waiting; then the quietest 300 ms after the first 15 s, if it's a pause, or wherever it is once 27 s are
    /// waiting. Returns an offset into `pending`. Same as find_cut in the Windows app.
    public static func findCut<C: RandomAccessCollection>(_ pending: C, rate: Int = AudioMath.sampleRate) -> Int?
    where C.Element == Float, C.Index == Int {
        if pending.count < 20 * rate { return nil }
        let frame = max(rate / 20, 1)  // 50 ms
        let frames = pending.count / frame
        if frames < 6 { return nil }
        var rms = [Float](repeating: 0, count: frames)
        let base = pending.startIndex
        for f in 0..<frames {
            var s: Float = 0
            let start = base + f * frame
            for j in start..<(start + frame) {
                let v = pending[j]
                s += v * v
            }
            rms[f] = (s / Float(frame)).squareRoot()
        }
        // 300 ms windows.
        var win = [Float](repeating: 0, count: frames - 5)
        for i in 0..<win.count {
            var s: Float = 0
            for k in 0..<6 { s += rms[i + k] }
            win[i] = s / 6
        }
        let lo = 15 * 20, hi = max(win.count - 4, 0)
        if hi <= lo { return nil }
        var i = lo
        for j in lo..<hi where win[j] < win[i] { i = j }  // the first quietest
        let sorted = rms.sorted()
        let median = sorted.count % 2 == 1 ? sorted[sorted.count / 2]
                                           : (sorted[sorted.count / 2 - 1] + sorted[sorted.count / 2]) / 2
        if win[i] > 0.5 * median && pending.count < 27 * rate {
            return nil  // no pause yet: wait for one (forced cut at 27 s)
        }
        return (i + 3) * frame
    }

    /// The end of what this take has said so far, for Whisper's prompt: at most the last 200 characters.
    public static func context(_ parts: [String]) -> String {
        let c = parts.joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines)
        return c.count <= 200 ? c : String(c.suffix(200))
    }

    /// How many prompt tokens a pass can use without cutting off its own words. WhisperKit decodes at most
    /// `context` tokens per 30 s window, prompt included (whisper.cpp, on Windows, has twice that), so a long
    /// piece needs room left for what was said: about 6 tokens a second, plus a few for the start. The word list
    /// is kept before the take's earlier words. Returns how many of each to keep (the word list from its start,
    /// the earlier words from their end).
    /// WhisperKit also feeds a prompt through the decoder one token at a time (whisper.cpp does it in one go), so
    /// each earlier-words token costs a decoder step on the pass you wait for after letting go: at most
    /// `maxEarlier` of them (the end of the last sentence or so), not Windows' full 200 characters.
    public static func promptBudget(seconds: Double, hint: Int, earlier: Int, context: Int = 224,
                                    maxEarlier: Int = 24) -> (hint: Int, earlier: Int) {
        let room = max(0, context - 4 - Int((min(seconds, 30) * 6).rounded(.up)) - 16)
        let h = min(hint, room)
        return (h, min(earlier, room - h, maxEarlier))
    }

    // ------------------------------------------------------------ Live preview

    /// The end of `text`, at most `max` characters, starting at a word ("…" in front when cut).
    public static func lastWords(_ text: String, max: Int = 48) -> String {
        if text.count <= max { return text }
        let tail = String(text.suffix(max))
        if let space = tail.firstIndex(of: " ") {
            let rest = tail[tail.index(after: space)...]
            if !rest.isEmpty { return "\u{2026}" + rest }
        }
        return "\u{2026}" + tail
    }

    // ------------------------------------------------------------ Repeat loops

    static func norm(_ word: Substring) -> String {
        word.trimmingCharacters(in: CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "'")).inverted)
            .lowercased()
    }

    /// A phrase of 1-6 words said 4+ times in a row, covering 10+ words: Whisper stuck in a loop, not
    /// "no no no no". Returns (first word, phrase length, repeats).
    public static func repeatRun(_ text: String) -> (start: Int, length: Int, repeats: Int)? {
        repeatRun(words: text.split(whereSeparator: { $0.isWhitespace }).map(norm))
    }

    static func repeatRun(words: [String]) -> (start: Int, length: Int, repeats: Int)? {
        let count = words.count
        if count < 10 { return nil }
        for i in 0..<count {
            for n in 1...6 {
                if i + n * 4 > count { break }
                var reps = 1
                while i + (reps + 1) * n <= count && words[(i + reps * n)..<(i + (reps + 1) * n)] == words[i..<(i + n)] {
                    reps += 1
                }
                if reps >= 4 && n * reps >= 10 { return (i, n, reps) }
            }
        }
        return nil
    }

    /// Keeps the first copy of each looping phrase.
    public static func collapseRepeats(_ text: String) -> String {
        var words = text.split(whereSeparator: { $0.isWhitespace }).map(String.init)
        while let r = repeatRun(words: words.map { norm(Substring($0)) }) {
            words.removeSubrange((r.start + r.length)..<(r.start + r.length * r.repeats))
        }
        return words.joined(separator: " ")
    }
}
