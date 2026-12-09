import XCTest
@testable import TalkToMeCore

/// Same cases as the Windows app's tests (rust/src/audio.rs, stt.rs, main.rs).
final class LongTakeTests: XCTestCase {
    func talk(_ n: Int) -> [Float] { (0..<n).map { sin(Float($0) * 0.05) * 0.3 } }

    func testCutsLongTakesAtAPause() {
        let r = AudioMath.sampleRate
        XCTAssertNil(LongTake.findCut(talk(19 * r)))  // 19 s: too early to cut
        // 18 s talk, 0.5 s pause, 3 s talk: cut inside the pause.
        var a = talk(18 * r)
        a += [Float](repeating: 0, count: r / 2)
        a += talk(3 * r)
        let cut = LongTake.findCut(a)
        XCTAssertNotNil(cut)
        XCTAssert((18 * r)...(18 * r + r / 2) ~= cut ?? -1, "cut at \(String(describing: cut))")
        // Works on a slice of the take too (the part not sent yet).
        let take = talk(5 * r) + a
        XCTAssertEqual(LongTake.findCut(take[(5 * r)...]), cut)
        // 22 s with no pause: wait; 27 s: forced cut.
        XCTAssertNil(LongTake.findCut(talk(22 * r)))
        XCTAssertNotNil(LongTake.findCut(talk(27 * r)))
    }

    func testCatchesRepeatLoops() {
        let looped = "And I have to. " + String(repeating: "I have to. ", count: 30) + "I have to"
        XCTAssertNotNil(LongTake.repeatRun(looped))
        XCTAssertEqual(LongTake.collapseRepeats(looped), "And I have to.")
        // Real speech with a few repeats is left alone.
        for ok in ["no no no no", "very very very very good", "We need to test, test, test it.", "Thank you. Thank you.",
                   "Hello from Talk To Me. This is a test of the Mac version, and it works."] {
            XCTAssertNil(LongTake.repeatRun(ok), ok)
        }
        let mid = "Start here. " + String(repeating: "go on and ", count: 6) + "then the rest."
        XCTAssertEqual(LongTake.collapseRepeats(mid), "Start here. go on and then the rest.")
    }

    func testPromptContextAndBudget() {
        XCTAssertEqual(LongTake.context([]), "")
        XCTAssertEqual(LongTake.context([" so far", "and more "]), "so far and more")
        XCTAssertEqual(LongTake.context([String(repeating: "é", count: 250)]).count, 200)  // whole characters
        // Short takes: the whole word list fits (WhisperKit keeps at most 111 prompt tokens anyway).
        XCTAssertEqual(LongTake.promptBudget(seconds: 3, hint: 100, earlier: 40).hint, 100)
        // A 27 s piece leaves room for its own words: earlier words go first, then the end of the word list.
        let b = LongTake.promptBudget(seconds: 27, hint: 30, earlier: 50)
        XCTAssertEqual(b.hint, 30)
        XCTAssertEqual(b.hint + b.earlier, 224 - 4 - 162 - 16)
        XCTAssertEqual(LongTake.promptBudget(seconds: 27, hint: 120, earlier: 50).earlier, 0)
        // Earlier words cost a decoder step each on WhisperKit: only the last few go in.
        XCTAssertEqual(LongTake.promptBudget(seconds: 5, hint: 0, earlier: 50).earlier, 24)
    }

    func testPreviewShowsLastWords() {
        XCTAssertEqual(LongTake.lastWords("short one", max: 48), "short one")
        XCTAssertEqual(LongTake.lastWords("alpha beta gamma delta", max: 12), "\u{2026}gamma delta")
    }
}
