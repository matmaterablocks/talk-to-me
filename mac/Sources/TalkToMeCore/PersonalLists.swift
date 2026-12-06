import Foundation

/// words.txt (hints for Whisper) and fixes.txt (find and replace after transcription), same files and format
/// as the Windows app. Plain text so they're easy to edit; re-read only when a file changes.
public final class PersonalLists {
    public static let wordsHeader = """
    # Your word list: names and jargon Talk To Me should spell your way.
    # One word or phrase per line. Saved changes apply to your next dictation, no restart needed.
    # The words are given to Whisper as hints (the first few hundred characters are used, so put the most important first).

    """
    public static let fixesHeader = """
    # Auto-fixes: words Whisper keeps getting wrong, and what they should be.
    # One per line:   heard as -> should be      e.g.   Matthew -> Mathew
    # Matches whole words, ignoring capitals. Saved changes apply to your next dictation, no restart needed.
    # Tip: menu bar > Fix a word... adds lines here for you.

    """

    public let wordsURL: URL
    public let fixesURL: URL
    public var maxHintChars: Int
    public private(set) var words: [String] = []
    public private(set) var hint = ""
    public private(set) var fixes: [String: String] = [:]
    private var fixRx: Rx?
    private var stamps: [URL: String] = [:]
    private let lock = NSLock()

    public init(folder: URL, starterWords: [String] = [], maxHintChars: Int = 500) {
        wordsURL = folder.appendingPathComponent("words.txt")
        fixesURL = folder.appendingPathComponent("fixes.txt")
        self.maxHintChars = maxHintChars
        let fm = FileManager.default
        if !fm.fileExists(atPath: wordsURL.path) {
            Self.write(wordsURL, Self.wordsHeader + starterWords.joined(separator: "\n") + "\n")
        }
        if !fm.fileExists(atPath: fixesURL.path) {
            Self.write(fixesURL, Self.fixesHeader)
        }
        refresh()
    }

    static func write(_ url: URL, _ text: String) {
        try? text.write(to: url, atomically: true, encoding: .utf8)
    }

    static func lines(_ url: URL) -> [String] {
        guard var raw = try? String(contentsOf: url, encoding: .utf8) else { return [] }
        if raw.hasPrefix("\u{FEFF}") { raw.removeFirst() }
        return raw.components(separatedBy: .newlines).map { $0.pyStrip() }
            .filter { !$0.isEmpty && !$0.hasPrefix("#") }
    }

    private func changed(_ url: URL) -> Bool {
        let attrs = try? FileManager.default.attributesOfItem(atPath: url.path)
        let stamp = attrs.map { "\(($0[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0)-\($0[.size] ?? 0)" } ?? "missing"
        if stamps[url] == stamp { return false }
        stamps[url] = stamp
        return true
    }

    /// Cheap when nothing changed (two stat calls).
    public func refresh() {
        lock.lock(); defer { lock.unlock() }
        if changed(wordsURL) {
            var seen = Set<String>()
            let ws = Self.lines(wordsURL).filter { seen.insert($0).inserted }
            var h = ""
            for w in ws {
                let next = h.isEmpty ? w : h + ", " + w
                if next.count > maxHintChars { break }
                h = next
            }
            words = ws
            hint = h
        }
        if changed(fixesURL) {
            var fx: [String: String] = [:]
            var order: [String] = []
            for ln in Self.lines(fixesURL) {
                guard let r = ln.range(of: "->") else { continue }
                let heard = String(ln[..<r.lowerBound]).pyStrip()
                let right = String(ln[r.upperBound...]).pyStrip()
                if heard.isEmpty { continue }
                if fx[heard.lowercased()] == nil { order.append(heard.lowercased()) }
                fx[heard.lowercased()] = right
            }
            fixes = fx
            if fx.isEmpty {
                fixRx = nil
            } else {
                // Longest first, like the Windows app (stable for equal lengths).
                let alts = order.map { NSRegularExpression.escapedPattern(for: $0).replacingOccurrences(of: "\\ ", with: " ")
                    .replacingOccurrences(of: " ", with: #"\s+"#) }
                    .enumerated().sorted { $0.element.count != $1.element.count ? $0.element.count > $1.element.count : $0.offset < $1.offset }
                    .map(\.element)
                fixRx = Rx(#"(?<![\w'])(?:"# + alts.joined(separator: "|") + #")(?!\w)(?!'(?!s\b)\w)"#, Rx.I)
            }
        }
    }

    static let SPACES = Rx(#"\s+"#)

    public func fix(_ text: String) -> String {
        lock.lock()
        let rx = fixRx, fx = fixes
        lock.unlock()
        guard let rx, !text.isEmpty else { return text }
        return rx.sub(text) { m in
            let got = m.text
            var right = fx[Self.SPACES.sub(got.lowercased(), " ")] ?? got
            // Keep a capital at the start of a sentence. Possessive 's still matches ("Matthew's").
            if let r0 = right.first, r0.isLowercase, let g0 = got.first, g0.isUppercase {
                right = right.capFirst
            }
            return right
        }
    }

    /// Menu bar > Fix a word...: "heard -> right", and optionally add the right spelling to the word list.
    public func addFix(heard h: String, right r: String, addWord: Bool) {
        let heard = h.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        let right = r.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        if heard.isEmpty { return }
        if heard != right {
            let cur = (try? String(contentsOf: fixesURL, encoding: .utf8)) ?? Self.fixesHeader
            var ls = cur.components(separatedBy: "\n").filter {
                ($0.components(separatedBy: "->").first ?? "").pyStrip().lowercased() != heard.lowercased() || !$0.contains("->")
            }
            while ls.last == "" { ls.removeLast() }
            ls.append("\(heard) -> \(right)")
            Self.write(fixesURL, ls.joined(separator: "\n") + "\n")
        }
        if addWord && !right.isEmpty && !words.contains(where: { $0.lowercased() == right.lowercased() }) {
            let cur = (try? String(contentsOf: wordsURL, encoding: .utf8)) ?? Self.wordsHeader
            Self.write(wordsURL, cur.pyRStrip("\n") + "\n" + right + "\n")
        }
        refresh()
    }
}
