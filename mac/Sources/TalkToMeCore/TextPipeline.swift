import Foundation

/// The text rules from talktome.py (the Windows app), ported line by line so both apps turn the same speech
/// into the same text. Tests/TalkToMeCoreTests/golden.json holds the Windows app's output for sample phrases
/// (made by mac/tools/make_golden.py) and the tests check this port matches it exactly.
/// When a rule changes in talktome.py, change it here too and re-run make_golden.py.
public struct TextOptions {
    public var removeFillers = true
    public var fixNumbers = true
    public var voicePunctuation = true
    public var voiceFormatting = true
    public var autoNumberedLists = true
    public var richPaste = true

    public init() {}
}

public enum TextPipeline {
    // ------------------------------------------------------------------ Text cleanup
    static let FILLERS = Rx(#"(?<![\w'])(?:um+|uh+|uhm+|erm+|ah+|hmm+|mm+)(?![\w'])[,.]?\s*"#, Rx.I)
    static let NEWPARA = Rx(#"[,.;]?\s*\bnew paragraph\b[,.;:]?\s*"#, Rx.I)
    static let NEWLINE = Rx(#"[,.;]?\s*\bnew line\b[,.;:]?\s*"#, Rx.I)
    static let HALLUCINATIONS: Set<String> = [
        "thank you.", "thanks for watching!", "thank you for watching.", "you", "bye.",
        "thanks for watching.", ".", "thank you so much for watching!", "subtitles by the amara.org community",
    ]

    // 9.30 -> 9:30 when it reads like a time: followed by am/pm/o'clock, or after a word like "at" or "by".
    static let TIME_AFTER_WORD = Rx(
        #"\b(at|by|from|until|till|to|around|about|before|after|since|is|it's|be|was|and|or|between)(\s+)"#
        + #"(1[0-2]|0?[1-9])\.([0-5]\d)(?!\d|[.,]\d|\s*(?:%|percent|million|billion|thousand|times|x\b|dollars|bucks|"#
        + #"euros|pounds|cents|kilo|kg|km|miles|meters|metres|feet|inches|pounds|grams|liters|litres|gb|mb|tb|degrees))"#, Rx.I)
    static let TIME_BEFORE_AMPM = Rx(#"\b(1[0-2]|0?[1-9])\.([0-5]\d)(?=\s*(?:a\.?m\b|p\.?m\b|o'clock))"#, Rx.I)
    // A letter O spoken for zero inside a number: 4O5, O8 1234, 20O.
    static let O_IN_NUMBER = Rx(#"\b(?=[\dOo]*\d)(?=[\dOo]*[Oo])[\dOo]{2,}\b"#)

    public static func fixNumbers(_ t0: String) -> String {
        var t = TIME_AFTER_WORD.sub(t0, "$1$2$3:$4")
        t = TIME_BEFORE_AMPM.sub(t, "$1:$2")
        return O_IN_NUMBER.sub(t) { $0.text.replacingOccurrences(of: "O", with: "0").replacingOccurrences(of: "o", with: "0") }
    }

    static let MANY_SPACES = Rx(#"[ \t]{2,}"#)
    static let SPACE_BEFORE_MARK = Rx(#" +([,.!?;:])"#)
    static let LEADING_MARKS = Rx(#"^[,.;:\s]+"#)
    static let LINE_START_LOWER = Rx(#"(^|\n)([a-z])"#)

    public static func localCleanup(_ text: String, _ o: TextOptions) -> String {
        var t = text.pyStrip()
        if o.removeFillers { t = FILLERS.sub(t, "") }
        t = NEWPARA.sub(t) { _ in "\n\n" }
        t = NEWLINE.sub(t) { _ in "\n" }
        t = MANY_SPACES.sub(t, " ")
        t = SPACE_BEFORE_MARK.sub(t, "$1")
        t = LEADING_MARKS.sub(t, "")
        if o.fixNumbers { t = fixNumbers(t) }
        // Capitalize the start of the text and of each new line.
        t = LINE_START_LOWER.sub(t) { ($0.group(1) ?? "") + ($0.group(2) ?? "").uppercased() }
        return t.pyStrip(" ")
    }

    static let WORDS_AZ = Rx(#"[a-z']+"#)

    /// Nothing worth pasting: empty, a known Whisper hallucination on a short take, or Whisper reading back
    /// its word-list hint on near-silence.
    public static func isJunk(_ raw: String, seconds: Double, hint: String) -> Bool {
        if raw.isEmpty { return true }
        if HALLUCINATIONS.contains(raw.lowercased().pyStrip()) && seconds < 2 { return true }
        let words = Set(WORDS_AZ.all(raw.lowercased()).map(\.text))
        let vocab = Set(WORDS_AZ.all(hint.lowercased()).map(\.text))
        return !words.isEmpty && words.isSubset(of: vocab)
    }

    // ------------------------------------------------------------------ Spoken formatting
    static let LIST_MARK = Rx(
        #"[,.;]?\s*\b(?<kind>"#
        + #"(?:end|stop|close|exit)\s+(?:of\s+)?(?:the\s+)?(?:bullet(?:ed)?\s+|numbered\s+)?(?:list|bullets|points)"#
        + #"|(?<loose>(?:and|in)\s+(?:of\s+)?list)"#
        + #"|(?:start\s+(?:a\s+)?|create\s+(?:a\s+)?|make\s+(?:a\s+)?)?bullet(?:ed)?[\s-]*(?:point[\s-]*)?list"#
        + #"|bullet[\s-]*points"#
        + #"|(?:start\s+(?:a\s+)?|create\s+(?:a\s+)?|make\s+(?:a\s+)?)?number(?:ed)?[\s-]*list"#
        + #"|(?<bullets>bullets)(?=[,.:;]|\s*$)"#
        + #")\b[,.;:]?\s*"#, Rx.I)
    static let BOLD = Rx(#"\b(?:start\s+)?bold\b[,.:;]?\s*(?<body>.+?)[,.;]?\s*\b(?:end|stop|un|close)[\s-]?bold\b"#,
                         [Rx.I, Rx.S])
    static let BOLD_LOOSE = Rx(#"(?:\bstart\s+bold\b[,.:;]?|\bbold[,.:;])\s*(?<body>.+?)[,.;]?\s*\b(?:and|in)\s+bold\b"#,
                               [Rx.I, Rx.S])
    static let BOLD_OPEN = Rx(#"^\s*(?:start\s+)?bold\b[,.:;]\s*(?<body>\S.*?)[\s.,;]*$"#, [Rx.I, Rx.S])
    static let SPOKEN_COLON = Rx(#"[,.]?\s*\bcolon\b[,.]?"#, Rx.I)
    static let ITEM_WORD = Rx(
        #"[,.;:]?\s*\b(?:bullet(?:\s+point)?|next\s+(?:item|bullet|point)|new\s+(?:item|bullet))\b[,.:;]?\s*"#
        + #"|\s*\n\s*"#, Rx.I)
    static let NUM_WORDS = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"]
    static let ORDINALS = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"]
    static let ORDINAL = Rx(
        #"(?:(?<=^)|(?<=[.!?:;]\s)|(?<=\n))\s*(?<ord>(?:"# + ORDINALS.joined(separator: "|") + #")(?:ly)?"#
        + #"|number\s+(?:"# + NUM_WORDS.joined(separator: "|") + #"|\d{1,2}))\b(?:\s+(?:of\s+all|thing|up|off))?[,.:;]?\s*"#,
        Rx.I)

    static func ordinalIndex(_ word: String) -> Int {
        let lw = word.lowercased()
        let w = lw.hasSuffix("ly") ? lw.replacingOccurrences(of: "ly", with: "") : lw
        if w.hasPrefix("number") {
            let n = w.split(whereSeparator: { $0.isWhitespace }).last.map(String.init) ?? ""
            if let i = Int(n), n.allSatisfy(\.isNumber) { return i }
            return (NUM_WORDS.firstIndex(of: n) ?? -1) + 1
        }
        return (ORDINALS.firstIndex(of: w) ?? -1) + 1
    }

    /// The longest run of in-order ordinals starting at 1 ("first ... second ... third"), or [].
    static func ordinalRun(_ text: String) -> [Rx.Match] {
        var run: [Rx.Match] = []
        for m in ORDINAL.all(text) {
            let i = ordinalIndex(m.group("ord") ?? "")
            if i == run.count + 1 {
                run.append(m)
            } else if i == 1 && run.count < 2 {
                run = [m]
            }
        }
        return run
    }

    static let ITEM_LEAD = Rx(#"^\s*(?:and|then|also)\b\s*"#, Rx.I)
    static let ITEM_TRAIL_AND = Rx(#"[,\s]+and$"#, Rx.I)
    static let ITEM_FIRST_WORD = Rx(#"^(\*\*)?(\w)"#)

    static func cleanItem(_ p0: String) -> String {
        var p = ITEM_LEAD.sub(p0.pyStrip(" ,.;:-\t\n"), "")
        p = ITEM_TRAIL_AND.sub(p, "").pyStrip(" ,.;:-")
        if p.isEmpty { return "" }
        return ITEM_FIRST_WORD.sub(p, count: 1) { ($0.group(1) ?? "") + ($0.group(2) ?? "").uppercased() }
    }

    static let AND_OR_START = Rx(#"(?:and|or)\b"#, Rx.I)
    static let WORD = Rx(#"\w+"#)
    static let AND_OR_SPLIT = Rx(#"\s+(?:and|or)\s+"#)

    /// Split on commas. "A, B, and send it to Sarah, Bob and Ann": everything after the "and ..." piece belongs
    /// to that last item. With shortOnly, only split when every piece is 3 words or fewer (a grocery list).
    static func commaSplit(_ sentence: String, shortOnly: Bool) -> [String] {
        let parts = sentence.components(separatedBy: ",").filter { !$0.pyStrip(" .;").isEmpty }.map { $0.pyStrip() }
        if parts.count < 2 { return [sentence] }
        var merged: [String] = []
        for p in parts {
            if let last = merged.last, AND_OR_START.matchStart(last) != nil, merged.count > 1 {
                merged[merged.count - 1] = last + ", " + p
            } else {
                merged.append(p)
            }
        }
        if merged.contains(where: { WORD.all($0).count > 3 }) {
            return shortOnly ? [sentence] : merged
        }
        // A short list: "eggs, milk and bread" -> eggs / milk / bread.
        let last = AND_OR_SPLIT.split(merged[merged.count - 1])
        return last.count == 2 ? Array(merged.dropLast()) + last : merged
    }

    static let HAS_SENTENCES = Rx(#"[.;?!]\s*\S"#)
    static let SENTENCE_SPLIT = Rx(#"(?<=[.;?!])\s+"#)

    static func items(_ seg: String, _ kind: String = "bullet") -> [String] {
        var parts: [String]
        let run = ordinalRun(seg)
        if ITEM_WORD.test(seg.pyStrip()) {
            parts = ITEM_WORD.split(seg)  // explicit markers win; punctuation inside items is kept
        } else if run.count >= 2 {
            parts = [seg.u(0, run[0].start)]
            for (i, m) in run.enumerated() {
                parts.append(seg.u(m.end, i + 1 < run.count ? run[i + 1].start : seg.u16len))
            }
        } else if HAS_SENTENCES.test(seg.pyStrip(" .;")) {
            parts = SENTENCE_SPLIT.split(seg).flatMap { commaSplit($0, shortOnly: true) }
        } else {
            parts = commaSplit(seg, shortOnly: false)
        }
        return parts.map(cleanItem).filter { !$0.isEmpty }
    }

    static let SENTENCE_END_THEN_MORE = Rx(#"[.!?]\s+(?=\S)"#)

    /// "first ... second ... third ..." (3 or more, in order) becomes a numbered list.
    /// The last item ends at its first sentence end when more text follows.
    static func autoNumbered(_ t: String) -> [(String, String)]? {
        let run = ordinalRun(t)
        if run.count < 3 { return nil }
        var items: [String] = []
        for (i, m) in run.enumerated() {
            items.append(t.u(m.end, i + 1 < run.count ? run[i + 1].start : t.u16len))
        }
        var last = items[items.count - 1]
        var after = ""
        if let m = SENTENCE_END_THEN_MORE.first(last) {
            after = last.u(m.end)
            last = last.u(0, m.end)
        }
        items[items.count - 1] = last
        return [("text", t.u(0, run[0].start)),
                ("num", items.map { $0.pyStrip() }.joined(separator: "\n")),
                ("text", after)]
    }

    static func render(_ pieces: [(String, String)]) -> String {
        var out = ""
        for (kind, seg0) in pieces {
            if kind == "text" {
                let seg = seg0.pyStrip()
                if seg.isEmpty { continue }
                if !out.isEmpty && !out.hasSuffix("\n") { out += "\n" }
                out += out.hasSuffix("\n") ? seg.capFirst : seg
            } else {
                let its = items(seg0, kind)
                if its.isEmpty { continue }
                if !out.isEmpty && !out.hasSuffix("\n") { out = out.pyRStrip() + "\n" }
                for (i, it) in its.enumerated() {
                    out += (kind == "num" ? "\(i + 1). " : "- ") + it + "\n"
                }
            }
        }
        return out.pyStrip("\n") + (out.hasSuffix("\n") ? "\n" : "")
    }

    static let NUMBER_WORD = Rx(#"\bnumber"#)

    /// Turns spoken formatting commands into Markdown.
    public static func applyFormatting(_ text: String, _ o: TextOptions) -> String {
        var t = SPOKEN_COLON.sub(text) { m in
            TALKING_ABOUT.test(m.string.u(0, m.start)) ? m.text : ":"
        }
        let boldBody: (Rx.Match) -> String = { "**" + ($0.group("body") ?? "").pyStrip(" ,.;") + "**" }
        var b = BOLD.sub(t, boldBody)
        b = BOLD_LOOSE.sub(b, boldBody)
        if b == t { b = BOLD_OPEN.sub(t, boldBody) }
        t = b
        var pieces: [(String, String)] = []
        var pos = 0
        var mode: String? = nil
        for m in LIST_MARK.all(t) {
            if m.start < pos { continue }
            let kind = (m.group("kind") ?? "").lowercased()
            let loose = m.group("loose") != nil
            if loose && mode == nil { continue }  // "and list" / "in list" are ordinary words unless a list is open
            let seg = t.u(pos, m.start)
            let closing = loose || ["end", "stop", "close", "exit"].contains(where: { kind.hasPrefix($0) }) || mode != nil
            if mode == nil && !closing {
                pieces.append(("text", seg + (t.u(m.start, m.start + 1) == "." ? "." : "")))
                mode = NUMBER_WORD.test(kind) ? "num" : "bullet"
            } else if let md = mode {
                pieces.append((md, seg))
                mode = nil
            } else {
                pieces.append(("text", seg))  // stray "end list"
            }
            pos = m.end
        }
        pieces.append((mode ?? "text", t.u(pos)))
        if pieces.count == 1 {
            // No "bullet list": "bullet" before two or more items, or first/second/third, still makes a list.
            let words = ITEM_WORD.all(t).filter { !$0.text.contains("\n") }
            if words.count >= 2 {
                pieces = [("text", t.u(0, words[0].start)), ("bullet", t.u(words[0].start))]
            } else if o.autoNumberedLists {
                pieces = autoNumbered(t) ?? pieces
            }
        }
        if pieces.count == 1 { return t }
        return render(pieces)
    }

    // ------------------------------------------------------------------ Spoken punctuation
    // Kinds: "L" attaches to the word before (", ; : ) ."), "R" attaches to the word after ("( and open quote"),
    // "J" joins both sides (hyphen, em dash). "E" marks end a sentence, so the next word is capitalized.
    static let PUNCT_WORDS: [(String, String, Character)] = [
        (#"semi[\s-]?colons?"#, ";", "L"),
        (#"colon"#, ":", "L"),
        (#"comma"#, ",", "L"),
        (#"(?:period|full\s+stop)"#, ".", "E"),
        (#"question\s+mark"#, "?", "E"),
        (#"exclamation\s+(?:point|mark)"#, "!", "E"),
        (#"(?:ellipsis|dot\s+dot\s+dot)"#, "...", "L"),
        (#"(?:open|left|start)\s+(?:paren|parens|parenthesis|parentheses|parenthese)"#, "(", "R"),
        (#"(?:close|closed|right|end)\s+(?:paren|parens|parenthesis|parentheses|parenthese)"#, ")", "L"),
        (#"(?:open|left)\s+bracket"#, "[", "R"),
        (#"(?:close|closed|right)\s+bracket"#, "]", "L"),
        (#"(?:open|begin|start)\s+quotes?"#, "\"", "R"),
        (#"(?:close|closed|end)\s+quotes?|unquote"#, "\"", "L"),
        (#"(?:em|m)[\s-]?dash|dash"#, "\u{2014}", "J"),
        (#"hyphen"#, "-", "J"),
    ]
    static let PUNCT_WORD = Rx(
        #"(?<pre>[ \t]*[,.;:!?]*[ \t]*)\b(?<w>"# + PUNCT_WORDS.map { "(?:\($0.0))" }.joined(separator: "|") + #")\b"#
        + #"(?<post>[,.;:!?]*)(?<sp>[ \t]*)"#, Rx.I)
    static let PUNCT_LOOKUP: [(Rx, String, Character)] = PUNCT_WORDS.map { (Rx("(?:" + $0.0 + ")$", Rx.I), $0.1, $0.2) }
    // Words that mean you're talking about the mark, not asking for it.
    static let TALKING_ABOUT = Rx(
        #"\b(?:a|an|the|this|that|each|every|one|no|any|your|my|oxford|serial|trial|grace|"#
        + #"waiting|time|same|short|long|test|cooling|of)\s*$"#, Rx.I)
    static let LOWER = "\u{E000}", UPPER = "\u{E001}"
    static let OF_AFTER = Rx(#"\s*of\b"#, Rx.I)
    static let SENTENCE_MARK = Rx(#"[.!?]"#)
    static let NOT_KEEP = Rx(#"[^.!?:;]"#)
    static let AFTER_LOWER = Rx(LOWER + #"(\s*)(?!I\b|I')([A-Z])(?=[a-z])"#)
    static let AFTER_UPPER = Rx(UPPER + #"(\s*)([a-z])"#)
    static let SPACE_BEFORE_CLOSER = Rx(#"[ \t]+([,.;:!?)\]])"#)
    static let SPACE_AFTER_OPENER = Rx(#"([(\[])[ \t]+"#)
    static let TRAILING_SPACE = Rx(#"[ \t]+(\n|$)"#)
    static let LEADING_SPACE = Rx(#"^[ \t]+"#)

    public static func applySpokenPunctuation(_ text: String) -> String {
        if !PUNCT_WORD.test(text) { return text }
        var t = PUNCT_WORD.sub(text) { m in
            if TALKING_ABOUT.test(m.string.u(0, m.start("w"))) { return m.text }
            let word = m.group("w") ?? ""
            if ["period", "dash"].contains(word.lowercased()), OF_AFTER.matchStart(m.string.u(m.end("w"))) != nil {
                return m.text  // "period of time", "dash of salt"
            }
            guard let (_, sym, kind) = PUNCT_LOOKUP.first(where: { $0.0.matchStart(word) != nil }) else { return m.text }
            let whisperEnd = SENTENCE_MARK.test(m.group("post") ?? "")  // Whisper thought a sentence ended here
            switch kind {
            case "R":
                // Keep a real sentence end and drop pause commas. "3. Open paren. Maybe" (the command said as its own
                // sentence) is all pauses, so both periods go.
                let keep = whisperEnd ? "" : NOT_KEEP.sub(m.group("pre") ?? "", "")
                return keep + " " + sym + (whisperEnd && keep.isEmpty ? LOWER : "")
            case "J":
                return sym + (whisperEnd ? LOWER : "")
            case "E":
                return sym + " " + UPPER
            default:
                return sym + " " + (whisperEnd ? LOWER : "")
            }
        }
        t = AFTER_LOWER.sub(t) { ($0.group(1) ?? "") + ($0.group(2) ?? "").lowercased() }
        t = AFTER_UPPER.sub(t) { ($0.group(1) ?? "") + ($0.group(2) ?? "").uppercased() }
        t = t.replacingOccurrences(of: LOWER, with: "").replacingOccurrences(of: UPPER, with: "")
        t = SPACE_BEFORE_CLOSER.sub(t, "$1")   // no space before closing marks
        t = SPACE_AFTER_OPENER.sub(t, "$1")    // none after opening ones
        t = MANY_SPACES.sub(t, " ")
        t = TRAILING_SPACE.sub(t, "$1")
        t = LEADING_SPACE.sub(t, "")
        return t
    }

    // ------------------------------------------------------------------ Rich text
    static let HAS_MARKDOWN = Rx(#"^(?:- |\d+\. )|\*\*"#, Rx.M)
    static let MD_BOLD = Rx(#"\*\*(.+?)\*\*"#)
    static let MD_ITEM = Rx(#"^(- |\d+\. )(.*)$"#)

    static func htmlEscape(_ s: String) -> String {
        s.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\"", with: "&quot;")
            .replacingOccurrences(of: "'", with: "&#x27;")
    }

    /// Small Markdown subset (bullets, numbers, bold, line breaks) to HTML for rich-text apps.
    public static func markdownToHTML(_ md: String) -> String? {
        if !HAS_MARKDOWN.test(md) { return nil }
        var out: [String] = []
        var openTag: String? = nil
        for line in md.components(separatedBy: "\n") {
            let esc = MD_BOLD.sub(htmlEscape(line), "<b>$1</b>")
            let m = MD_ITEM.matchStart(esc)
            let tag: String? = m.map { $0.group(1) == "- " ? "ul" : "ol" }
            if tag != openTag {
                if let o = openTag { out.append("</\(o)>") }
                if let t = tag { out.append("<\(t)>") }
                openTag = tag
            }
            if let m {
                out.append("<li>\(m.group(2) ?? "")</li>")
            } else if !esc.pyStrip().isEmpty {
                out.append("<div>\(esc)</div>")
            }
        }
        if let o = openTag { out.append("</\(o)>") }
        return out.joined()
    }

    // ------------------------------------------------------------------ Whole pipeline
    /// What talktome.py's _handle does with Whisper's words, in the same order.
    public static func process(_ raw: String, _ o: TextOptions, fix: (String) -> String) -> (text: String, html: String?) {
        var text = fix(localCleanup(raw, o))
        if o.voicePunctuation { text = applySpokenPunctuation(text) }
        if o.voiceFormatting { text = applyFormatting(text, o) }
        let html = (o.richPaste && o.voiceFormatting && !text.isEmpty) ? markdownToHTML(text) : nil
        return (text, html)
    }
}
