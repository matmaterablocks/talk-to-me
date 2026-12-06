import AppKit
import TalkToMeCore

/// Menu bar > Fix a word...: "heard as -> should be", saved in fixes.txt (and the word list).
enum FixWord {
    static func ask(lists: PersonalLists, lastText: String?) {
        NSApp.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.messageText = "Fix a word"
        alert.informativeText = "When Talk To Me hears this, type this instead. Applies from your next dictation."
            + (lastText.map { "\n\nLast dictation: \u{201C}\($0.prefix(200))\u{201D}" } ?? "")
        let heard = NSTextField(frame: NSRect(x: 0, y: 58, width: 320, height: 24))
        heard.placeholderString = "Heard as (e.g. Matthew)"
        let right = NSTextField(frame: NSRect(x: 0, y: 28, width: 320, height: 24))
        right.placeholderString = "Should be (e.g. Mathew)"
        let add = NSButton(checkboxWithTitle: "Also add it to my word list", target: nil, action: nil)
        add.frame = NSRect(x: 0, y: 0, width: 320, height: 22)
        add.state = .on
        let box = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 84))
        [heard, right, add].forEach(box.addSubview)
        alert.accessoryView = box
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Cancel")
        alert.window.initialFirstResponder = heard
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let h = heard.stringValue.trimmingCharacters(in: .whitespaces)
        let r = right.stringValue.trimmingCharacters(in: .whitespaces)
        guard !h.isEmpty, !r.isEmpty else { return }
        lists.addFix(heard: h, right: r, addWord: add.state == .on)
        Log.info("Added a fix (word list: \(add.state == .on))")
    }
}
