import Foundation

/// A small wrapper around NSRegularExpression that reads like Python's `re`, so the text rules ported from
/// talktome.py (Windows) stay easy to compare line by line. All positions are UTF-16 offsets (NSString).
public struct Rx {
    public let re: NSRegularExpression

    public init(_ pattern: String, _ options: NSRegularExpression.Options = []) {
        do {
            re = try NSRegularExpression(pattern: pattern, options: options)
        } catch {
            fatalError("Bad pattern \(pattern): \(error)")
        }
    }

    public static let I: NSRegularExpression.Options = .caseInsensitive
    public static let S: NSRegularExpression.Options = .dotMatchesLineSeparators
    public static let M: NSRegularExpression.Options = .anchorsMatchLines

    public struct Match {
        public let result: NSTextCheckingResult
        public let ns: NSString
        public var string: String { ns as String }
        public var start: Int { result.range.location }
        public var end: Int { result.range.location + result.range.length }
        public var text: String { ns.substring(with: result.range) }

        public func group(_ i: Int) -> String? {
            let r = result.range(at: i)
            return r.location == NSNotFound ? nil : ns.substring(with: r)
        }

        public func group(_ name: String) -> String? {
            let r = result.range(withName: name)
            return r.location == NSNotFound ? nil : ns.substring(with: r)
        }

        public func start(_ name: String) -> Int { result.range(withName: name).location }
        public func end(_ name: String) -> Int {
            let r = result.range(withName: name)
            return r.location + r.length
        }
    }

    /// re.finditer
    public func all(_ s: String) -> [Match] {
        let ns = s as NSString
        return re.matches(in: s, range: NSRange(location: 0, length: ns.length)).map { Match(result: $0, ns: ns) }
    }

    /// re.search
    public func first(_ s: String) -> Match? {
        let ns = s as NSString
        guard let r = re.firstMatch(in: s, range: NSRange(location: 0, length: ns.length)) else { return nil }
        return Match(result: r, ns: ns)
    }

    public func test(_ s: String) -> Bool { first(s) != nil }

    /// re.match: only at the very start of the string.
    public func matchStart(_ s: String) -> Match? {
        let ns = s as NSString
        guard let r = re.firstMatch(in: s, options: .anchored, range: NSRange(location: 0, length: ns.length))
        else { return nil }
        return Match(result: r, ns: ns)
    }

    /// re.sub with a function. count 0 = all.
    public func sub(_ s: String, count: Int = 0, _ f: (Match) -> String) -> String {
        let ns = s as NSString
        var out = ""
        var pos = 0
        var n = 0
        for m in all(s) {
            if count > 0 && n >= count { break }
            out += ns.substring(with: NSRange(location: pos, length: m.start - pos))
            out += f(m)
            pos = m.end
            n += 1
        }
        out += ns.substring(from: pos)
        return out
    }

    /// re.sub with a template; groups are $1, $2 (ICU style).
    public func sub(_ s: String, _ template: String) -> String {
        let ns = s as NSString
        return re.stringByReplacingMatches(in: s, range: NSRange(location: 0, length: ns.length), withTemplate: template)
    }

    /// re.split (patterns without capture groups).
    public func split(_ s: String) -> [String] {
        let ns = s as NSString
        var out: [String] = []
        var pos = 0
        for m in all(s) {
            out.append(ns.substring(with: NSRange(location: pos, length: m.start - pos)))
            pos = m.end
        }
        out.append(ns.substring(from: pos))
        return out
    }
}

// Python string helpers, so the port reads like the original.
public extension String {
    /// s[a:b] in UTF-16 offsets.
    func u(_ a: Int, _ b: Int? = nil) -> String {
        let ns = self as NSString
        let end = min(b ?? ns.length, ns.length)
        let start = min(max(a, 0), end)
        return ns.substring(with: NSRange(location: start, length: end - start))
    }

    var u16len: Int { (self as NSString).length }

    /// Python str.strip(chars). With no chars: whitespace.
    func pyStrip(_ chars: String? = nil) -> String { pyRStrip(chars).pyLStrip(chars) }

    func pyLStrip(_ chars: String? = nil) -> String {
        let set = chars.map { Set($0) }
        var s = Substring(self)
        while let c = s.first, set?.contains(c) ?? c.isWhitespace { s = s.dropFirst() }
        return String(s)
    }

    func pyRStrip(_ chars: String? = nil) -> String {
        let set = chars.map { Set($0) }
        var s = Substring(self)
        while let c = s.last, set?.contains(c) ?? c.isWhitespace { s = s.dropLast() }
        return String(s)
    }

    /// seg[0].upper() + seg[1:]
    var capFirst: String {
        guard let c = first else { return self }
        return c.uppercased() + dropFirst()
    }
}
