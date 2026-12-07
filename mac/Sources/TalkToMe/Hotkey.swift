import AppKit
import TalkToMeCore

/// Watches the talk keys anywhere on the Mac (needs Accessibility permission). Only watches: it never blocks
/// or changes a key press, so every normal shortcut keeps working.
@MainActor
final class Hotkey {
    /// The ready-made choices in the menu, plus "custom" (keys the person recorded).
    static let presets: [(id: String, combo: KeyCombo, title: String)] = [
        ("ctrl_option", .controlOption, "Control + Option (\u{2303}\u{2325})"),
        ("fn", .fn, "Fn / Globe (\u{1F310})"),
        ("right_option", .rightOption, "Right Option (\u{2325})"),
        ("right_command", .rightCommand, "Right Command (\u{2318})"),
    ]

    var combo: KeyCombo = .controlOption
    var paused = false   // while recording new talk keys
    /// Key down. extras = other modifier families held too (Shift: switch speed; Command: scratchpad).
    var onPress: @MainActor (Set<KeyCombo.Family>) -> Void = { _ in }
    var onRelease: @MainActor () -> Void = {}
    /// A normal key pressed while the talk keys are held (so it was a shortcut, not dictation).
    var onOtherKey: @MainActor () -> Void = {}
    /// A normal key pressed while the talk keys are up (stops a hands-free take). Passes the modifier flags.
    var onLooseKey: @MainActor (Int, NSEvent.ModifierFlags) -> Void = { _, _ in }
    var onShift: @MainActor () -> Void = {}
    var onCommand: @MainActor () -> Void = {}

    private var monitors: [Any] = []
    private var state = KeyState()
    private(set) var held = false

    var label: String { combo.label }

    func start() {
        stop()
        // AppKit calls these on the main thread.
        let mask: NSEvent.EventTypeMask = [.flagsChanged, .keyDown, .keyUp]
        if let g = NSEvent.addGlobalMonitorForEvents(matching: mask, handler: { [weak self] e in
            MainActor.assumeIsolated { self?.handle(e) }
        }) { monitors.append(g) }
        if let l = NSEvent.addLocalMonitorForEvents(matching: mask, handler: { [weak self] e in
            MainActor.assumeIsolated { self?.handle(e) }
            return e
        }) { monitors.append(l) }
    }

    func stop() {
        monitors.forEach { NSEvent.removeMonitor($0) }
        monitors = []
        held = false
        state.reset()
    }

    private func extras() -> Set<KeyCombo.Family> {
        var fams = Set<KeyCombo.Family>()
        for code in state.down { if let f = KeyCombo.Family.of(code) { fams.insert(f) } }
        return fams.subtracting(combo.families)
    }

    private func handle(_ e: NSEvent) {
        if paused { return }
        let code = Int(e.keyCode)
        switch e.type {
        case .keyDown:
            if e.isARepeat { return }
            if combo.keyCodes.contains(code) {
                state.key(code, isDown: true)   // an F-key that is part of the talk keys
            } else {
                if held { onOtherKey() } else { onLooseKey(code, e.modifierFlags) }
                return
            }
        case .keyUp:
            guard combo.keyCodes.contains(code) else { return }
            state.key(code, isDown: false)
        case .flagsChanged:
            let before = extras()
            state.modifiersChanged(raw: e.modifierFlags.rawValue, fn: e.modifierFlags.contains(.function))
            if held {
                let added = extras().subtracting(before)
                if added.contains(.shift) { onShift() }
                if added.contains(.command) { onCommand() }
            }
        default:
            return
        }
        let now = combo.isHeld(state.down)
        if now && !held {
            held = true
            onPress(extras())
        } else if !now && held {
            held = false
            onRelease()
        }
    }

    nonisolated static var trusted: Bool { AXIsProcessTrusted() }

    /// Shows macOS's own "allow Accessibility" prompt (only the first time) and adds the app to the list.
    nonisolated static func askForTrust() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
    }
}
