import XCTest
@testable import TalkToMeCore

/// The Mac app must turn speech into exactly the same text as the Windows app. golden.json is the Windows
/// app's output (mac/tools/make_golden.py runs talktome.py's own text code).
final class GoldenTests: XCTestCase {
    struct Golden: Decodable {
        struct Case: Decodable { let config: String; let raw: String; let text: String; let html: String? }
        let configs: [String: [String: Bool]]
        let words: String
        let fixes: String
        let hint: String
        let cases: [Case]
    }

    func load() throws -> Golden {
        let url = try XCTUnwrap(Bundle.module.url(forResource: "golden", withExtension: "json"))
        return try JSONDecoder().decode(Golden.self, from: Data(contentsOf: url))
    }

    func lists(_ g: Golden) throws -> PersonalLists {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ttm-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try g.words.write(to: dir.appendingPathComponent("words.txt"), atomically: true, encoding: .utf8)
        try g.fixes.write(to: dir.appendingPathComponent("fixes.txt"), atomically: true, encoding: .utf8)
        return PersonalLists(folder: dir)
    }

    func testMatchesWindowsApp() throws {
        let g = try load()
        let l = try lists(g)
        XCTAssertEqual(l.hint, g.hint)
        var failures = 0
        for c in g.cases {
            let cfg = g.configs[c.config] ?? [:]
            var o = TextOptions()
            o.removeFillers = cfg["remove_fillers"] ?? true
            o.fixNumbers = cfg["fix_numbers"] ?? true
            o.voicePunctuation = cfg["voice_punctuation"] ?? true
            o.voiceFormatting = cfg["voice_formatting"] ?? true
            o.autoNumberedLists = cfg["auto_numbered_lists"] ?? true
            o.richPaste = cfg["rich_paste"] ?? true
            let out = TextPipeline.process(c.raw, o, fix: l.fix)
            if out.text != c.text || out.html != c.html {
                failures += 1
                XCTFail("[\(c.config)] \(c.raw.debugDescription)\n  want \(c.text.debugDescription) \(c.html ?? "-")\n  got  \(out.text.debugDescription) \(out.html ?? "-")")
            }
        }
        print("Golden cases: \(g.cases.count - failures)/\(g.cases.count) match the Windows app")
    }

    func testJunk() {
        XCTAssertTrue(TextPipeline.isJunk("", seconds: 1, hint: ""))
        XCTAssertTrue(TextPipeline.isJunk("Thank you.", seconds: 1, hint: ""))
        XCTAssertFalse(TextPipeline.isJunk("Thank you.", seconds: 3, hint: ""))
        XCTAssertTrue(TextPipeline.isJunk("Claude, Anthropic", seconds: 3, hint: "Claude, Anthropic, GitHub"))
        XCTAssertFalse(TextPipeline.isJunk("Ask Claude", seconds: 3, hint: "Claude, Anthropic"))
    }

    func testAddFix() throws {
        let g = try load()
        let l = try lists(g)
        l.addFix(heard: "Jon  Doe", right: "John Doe", addWord: true)
        XCTAssertEqual(l.fix("I met jon doe today"), "I met John Doe today")
        XCTAssertTrue(l.words.contains("John Doe"))
    }

    func testQuietAtRelease() {
        let sr = AudioMath.sampleRate
        var a = [Float](repeating: 0.001, count: sr * 2)
        for i in (sr / 2)..<(sr * 3 / 2) { a[i] = 0.3 * sin(Float(i) * 0.05) }
        XCTAssertTrue(AudioMath.quietAtRelease(a))      // talked, then a pause before release
        XCTAssertFalse(AudioMath.quietAtRelease(Array(a[0..<(sr * 3 / 2)])))  // still talking at release
        XCTAssertFalse(AudioMath.quietAtRelease([Float](repeating: 0.1, count: 100)))  // too short
    }

    func testSettingsRoundTrip() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ttm-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let s = Settings(folder: dir)
        XCTAssertEqual(s.string("hotkey"), "ctrl_option")
        XCTAssertEqual(s.string("speed"), "accurate")  // new installs start on Accurate (short phrases via Fast)
        s["speed"] = "fast"
        XCTAssertEqual(Settings(folder: dir).string("speed"), "fast")
        XCTAssertFalse(s.bool("keep_mic_ready"))
    }
}

final class KeyComboTests: XCTestCase {
    func testPresets() {
        XCTAssertEqual(KeyCombo.controlOption.label, "\u{2303}\u{2325}")
        XCTAssertEqual(KeyCombo.rightOption.label, "right \u{2325}")
        XCTAssertTrue(KeyCombo.controlOption.isHeld([62, 58]))   // right Control + left Option
        XCTAssertFalse(KeyCombo.controlOption.isHeld([59]))
        XCTAssertTrue(KeyCombo.rightOption.isHeld([61, 56]))
        XCTAssertFalse(KeyCombo.rightOption.isHeld([58]))
    }

    func testRecorded() throws {
        let c = try KeyCombo.fromRecorded([59, 56]).get()          // left Control + left Shift
        XCTAssertEqual(c, KeyCombo([.family(.control), .family(.shift)]))
        XCTAssertTrue(c.isHeld([62, 60]))
        XCTAssertEqual(c.label, "\u{2303}\u{21E7}")
        XCTAssertEqual(try KeyCombo.fromRecorded([54]).get(), KeyCombo.rightCommand)
        XCTAssertEqual(try KeyCombo.fromRecorded([105]).get().label, "F13")
        XCTAssertEqual(try KeyCombo.fromRecorded([59, 105]).get().label, "\u{2303}F13")
        XCTAssertEqual(KeyCombo.fromRecorded([59, 0]), .failure(.typesText))   // Control + A
        XCTAssertEqual(KeyCombo.fromRecorded([60]), .failure(.shiftAlone))
        XCTAssertEqual(KeyCombo.fromRecorded([]), .failure(.empty))
        XCTAssertEqual(KeyCombo.fromRecorded([105, 107]), .failure(.tooManyFKeys))
    }

    func testStored() {
        let c = KeyCombo([.family(.command), .key(61)])
        XCTAssertEqual(KeyCombo(stored: c.stored), c)
        XCTAssertNil(KeyCombo(stored: ["bogus"]))
        XCTAssertNil(KeyCombo(stored: []))
    }

    func testKeyState() {
        var s = KeyState()
        s.modifiersChanged(raw: 0x1 | 0x40, fn: false)   // left Control + right Option
        XCTAssertEqual(s.down, [59, 61])
        XCTAssertTrue(KeyCombo.controlOption.isHeld(s.down))
        s.modifiersChanged(raw: 0x40, fn: true)
        XCTAssertEqual(s.down, [61, 63])
        s.key(105, isDown: true)
        XCTAssertTrue(s.down.contains(105))
    }
}
