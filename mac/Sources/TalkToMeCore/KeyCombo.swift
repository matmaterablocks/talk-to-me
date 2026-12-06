import Foundation

/// The talk keys, as plain data so the logic is testable without a Mac.
/// Keys are macOS virtual key codes (kVK_*). A combo is a list of parts: a modifier "family" (either side
/// counts, e.g. Control), or one exact key (right Option, Fn, F13).
public struct KeyCombo: Equatable {
    public enum Family: String, CaseIterable {
        case control, option, command, shift, fn

        public var codes: Set<Int> {
            switch self {
            case .control: return [59, 62]
            case .option: return [58, 61]
            case .command: return [55, 54]
            case .shift: return [56, 60]
            case .fn: return [63]
            }
        }

        public var symbol: String {
            switch self {
            case .control: return "\u{2303}"
            case .option: return "\u{2325}"
            case .command: return "\u{2318}"
            case .shift: return "\u{21E7}"
            case .fn: return "Fn"
            }
        }

        public var name: String {
            switch self {
            case .control: return "Control"
            case .option: return "Option"
            case .command: return "Command"
            case .shift: return "Shift"
            case .fn: return "Fn"
            }
        }

        public static func of(_ code: Int) -> Family? { allCases.first { $0.codes.contains(code) } }
    }

    public enum Part: Equatable {
        case family(Family)
        case key(Int)
    }

    public var parts: [Part]

    public init(_ parts: [Part]) { self.parts = parts }

    // Ready-made choices in the menu.
    public static let controlOption = KeyCombo([.family(.control), .family(.option)])
    public static let fn = KeyCombo([.key(63)])
    public static let rightOption = KeyCombo([.key(61)])
    public static let rightCommand = KeyCombo([.key(54)])

    /// Device-dependent flag bits (NX_DEVICE*KEYMASK): which side of each modifier is down.
    public static let sideMasks: [Int: UInt] = [59: 0x1, 62: 0x2000, 56: 0x2, 60: 0x4, 55: 0x8, 54: 0x10, 58: 0x20, 61: 0x40]

    public static let fKeys: [Int: String] = [
        122: "F1", 120: "F2", 99: "F3", 118: "F4", 96: "F5", 97: "F6", 98: "F7", 100: "F8", 101: "F9", 109: "F10",
        103: "F11", 111: "F12", 105: "F13", 107: "F14", 113: "F15", 106: "F16", 64: "F17", 79: "F18", 80: "F19", 90: "F20",
    ]

    public static func isModifier(_ code: Int) -> Bool { Family.of(code) != nil }

    /// Keys someone held down while recording -> a combo, or a reason it can't be used.
    /// One modifier on its own keeps its side (right Option is not left Option); with several, either side counts.
    public static func fromRecorded(_ codes: Set<Int>) -> Result<KeyCombo, ComboError> {
        if codes.isEmpty { return .failure(.empty) }
        if codes.contains(where: { !isModifier($0) && fKeys[$0] == nil }) { return .failure(.typesText) }
        let mods = codes.filter(isModifier)
        let fs = codes.filter { fKeys[$0] != nil }.sorted()
        if fs.count > 1 { return .failure(.tooManyFKeys) }
        if fs.isEmpty && mods.count == 1, let only = mods.first {
            if Family.of(only) == .shift { return .failure(.shiftAlone) }
            return .success(KeyCombo([.key(only)]))
        }
        var parts: [Part] = []
        for f in Family.allCases where !mods.filter({ Family.of($0) == f }).isEmpty {
            parts.append(f == .fn ? .key(63) : .family(f))
        }
        parts += fs.map { .key($0) }
        return .success(KeyCombo(parts))
    }

    public enum ComboError: Error, Equatable {
        case empty, typesText, tooManyFKeys, shiftAlone

        public var message: String {
            switch self {
            case .empty: return "No keys were held."
            case .typesText: return "Letters, numbers and other typing keys would type while you talk. Use modifier keys (\u{2303} \u{2325} \u{2318} \u{21E7} Fn) and at most one F-key."
            case .tooManyFKeys: return "Use at most one F-key."
            case .shiftAlone: return "Shift on its own would start listening every time you type a capital letter. Add another key."
            }
        }
    }

    /// Stored in config.json as e.g. ["family:control", "key:61"].
    public var stored: [String] {
        parts.map {
            switch $0 {
            case .family(let f): return "family:\(f.rawValue)"
            case .key(let k): return "key:\(k)"
            }
        }
    }

    public init?(stored: [String]) {
        var ps: [Part] = []
        for s in stored {
            let bits = s.split(separator: ":", maxSplits: 1).map(String.init)
            guard bits.count == 2 else { return nil }
            if bits[0] == "family", let f = Family(rawValue: bits[1]) {
                ps.append(.family(f))
            } else if bits[0] == "key", let k = Int(bits[1]) {
                ps.append(.key(k))
            } else {
                return nil
            }
        }
        if ps.isEmpty { return nil }
        parts = ps
    }

    public static func keyName(_ code: Int, sided: Bool) -> String {
        if let f = fKeys[code] { return f }
        guard let fam = Family.of(code) else { return "key \(code)" }
        if fam == .fn || !sided { return fam.symbol }
        return ([62, 61, 54, 60].contains(code) ? "right " : "left ") + fam.symbol
    }

    /// Short label like "⌃⌥", "right ⌥", "⌃⇧F13".
    public var label: String {
        var out = ""
        for p in parts {
            switch p {
            case .family(let f): out += f.symbol
            case .key(let k): out += (out.isEmpty ? "" : (Self.fKeys[k] != nil || k == 63 ? "" : " ")) + Self.keyName(k, sided: parts.count == 1)
            }
        }
        return out
    }

    /// Families that are part of this combo, so holding them isn't an "extra" (Shift for speed, Command for
    /// scratchpad only work when they aren't already talk keys).
    public var families: Set<Family> {
        Set(parts.compactMap {
            switch $0 {
            case .family(let f): return f
            case .key(let k): return Family.of(k)
            }
        })
    }

    public var keyCodes: Set<Int> {
        Set(parts.flatMap { p -> [Int] in
            switch p {
            case .family(let f): return Array(f.codes)
            case .key(let k): return [k]
            }
        })
    }

    public func isHeld(_ down: Set<Int>) -> Bool {
        parts.allSatisfy {
            switch $0 {
            case .family(let f): return !f.codes.isDisjoint(with: down)
            case .key(let k): return down.contains(k)
            }
        }
    }
}

/// Which keys are down right now, from macOS key events.
public struct KeyState {
    public private(set) var down: Set<Int> = []

    public init() {}

    /// A flagsChanged event: `raw` is the event's modifierFlags.rawValue, `fn` whether the Fn flag is set.
    public mutating func modifiersChanged(raw: UInt, fn: Bool) {
        for (code, mask) in KeyCombo.sideMasks {
            if raw & mask != 0 { down.insert(code) } else { down.remove(code) }
        }
        if fn { down.insert(63) } else { down.remove(63) }
    }

    public mutating func key(_ code: Int, isDown: Bool) {
        if isDown { down.insert(code) } else { down.remove(code) }
    }

    public mutating func reset() { down = [] }
}
