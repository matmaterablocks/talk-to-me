import AppKit
import Carbon.HIToolbox

/// Watches the talk keys anywhere on the Mac (needs Accessibility permission). Only watches: it never blocks
/// or changes a key press, so every normal shortcut keeps working.
@MainActor
final class Hotkey {
    enum Combo: String, CaseIterable {
        case ctrlOption = "ctrl_option", fn = "fn", rightOption = "right_option", rightCommand = "right_command"

        var label: String {
            switch self {
            case .ctrlOption: return "Control + Option (\u{2303}\u{2325})"
            case .fn: return "Fn / Globe (\u{1F310})"
            case .rightOption: return "Right Option (\u{2325})"
            case .rightCommand: return "Right Command (\u{2318})"
            }
        }

        var short: String {
            switch self {
            case .ctrlOption: return "\u{2303}\u{2325}"
            case .fn: return "Fn"
            case .rightOption: return "right \u{2325}"
            case .rightCommand: return "right \u{2318}"
            }
        }
    }

    var combo: Combo = .ctrlOption
    /// Key down. Flags say what else was held (Shift: switch speed; Command: talk into the scratchpad).
    var onPress: @MainActor (NSEvent.ModifierFlags) -> Void = { _ in }
    var onRelease: @MainActor () -> Void = {}
    /// A normal key pressed while the talk keys are held (so it was a shortcut, not dictation).
    var onOtherKey: @MainActor () -> Void = {}
    var onShift: @MainActor () -> Void = {}
    var onCommand: @MainActor () -> Void = {}

    private var monitors: [Any] = []
    private(set) var held = false
    private var fnDown = false, rightOptDown = false, rightCmdDown = false

    func start() {
        stop()
        // AppKit calls these on the main thread.
        if let g = NSEvent.addGlobalMonitorForEvents(matching: [.flagsChanged, .keyDown], handler: { [weak self] e in
            MainActor.assumeIsolated { self?.handle(e) }
        }) { monitors.append(g) }
        if let l = NSEvent.addLocalMonitorForEvents(matching: [.flagsChanged, .keyDown], handler: { [weak self] e in
            MainActor.assumeIsolated { self?.handle(e) }
            return e
        }) { monitors.append(l) }
    }

    func stop() {
        monitors.forEach { NSEvent.removeMonitor($0) }
        monitors = []
        held = false
    }

    private func handle(_ e: NSEvent) {
        if e.type == .keyDown {
            if held && !e.isARepeat { onOtherKey() }
            return
        }
        let f = e.modifierFlags.intersection(.deviceIndependentFlagsMask)
        switch Int(e.keyCode) {
        case kVK_Function: fnDown = f.contains(.function)
        case kVK_RightOption: rightOptDown = f.contains(.option)
        case kVK_RightCommand: rightCmdDown = f.contains(.command)
        default: break
        }
        if !f.contains(.option) { rightOptDown = false }
        if !f.contains(.command) { rightCmdDown = false }
        let now = comboHeld(f)
        if now && !held {
            held = true
            onPress(f)
        } else if !now && held {
            held = false
            onRelease()
        } else if held {
            let code = Int(e.keyCode)
            if (code == kVK_Shift || code == kVK_RightShift) && f.contains(.shift) { onShift() }
            if (code == kVK_Command || code == kVK_RightCommand) && f.contains(.command) && combo != .rightCommand {
                onCommand()
            }
        }
    }

    private func comboHeld(_ f: NSEvent.ModifierFlags) -> Bool {
        switch combo {
        case .ctrlOption: return f.contains(.control) && f.contains(.option)
        case .fn: return fnDown
        case .rightOption: return rightOptDown
        case .rightCommand: return rightCmdDown
        }
    }

    nonisolated static var trusted: Bool { AXIsProcessTrusted() }

    /// Shows macOS's own "allow Accessibility" prompt (only the first time) and adds the app to the list.
    nonisolated static func askForTrust() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
    }
}
