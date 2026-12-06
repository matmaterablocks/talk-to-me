import AppKit
import SwiftUI
import TalkToMeCore

final class KeyRecorderModel: ObservableObject {
    @Published var holding = ""                 // what's held right now
    @Published var result: KeyCombo? = nil
    @Published var error: String? = nil
}

struct KeyRecorderView: View {
    @ObservedObject var model: KeyRecorderModel
    var onUse: (KeyCombo) -> Void
    var onCancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Choose your talk keys").font(.title3.bold())
            Text("Hold down the keys you want to use, then let go. Use modifier keys (\u{2303} Control, \u{2325} Option, "
                 + "\u{2318} Command, \u{21E7} Shift, Fn), alone or together, and at most one F-key.")
                .foregroundColor(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            ZStack {
                RoundedRectangle(cornerRadius: 10).fill(Color.secondary.opacity(0.12))
                Text(display).font(.system(size: 26, weight: .semibold, design: .rounded))
                    .foregroundColor(model.error == nil ? .primary : .secondary)
            }
            .frame(height: 70)
            if let e = model.error {
                Text(e).foregroundColor(Brand.amber).fixedSize(horizontal: false, vertical: true)
            } else if model.result != nil {
                Text("Hold these to talk. Shift and Command still switch speed and go to the scratchpad, unless they're part of your keys.")
                    .foregroundColor(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Button("Cancel") { onCancel() }
                Spacer()
                Button("Use these keys") { if let c = model.result { onUse(c) } }
                    .disabled(model.result == nil)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(22)
        .frame(width: 440)
    }

    var display: String {
        if !model.holding.isEmpty { return model.holding }
        if let r = model.result { return r.label }
        return "Hold keys now..."
    }
}

/// Menu bar > Talk keys > Choose my own...: records the keys you hold in a small window.
final class KeyRecorder {
    let model = KeyRecorderModel()
    private var window: NSWindow?
    private var monitor: Any?
    private var down = Set<Int>()
    private var peak = Set<Int>()
    var onDone: (KeyCombo?) -> Void = { _ in }

    func show() {
        model.result = nil
        model.error = nil
        model.holding = ""
        down = []
        peak = []
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: 260),
                             styleMask: [.titled, .closable], backing: .buffered, defer: false)
            w.title = "Talk keys"
            w.isReleasedWhenClosed = false
            w.contentView = NSHostingView(rootView: KeyRecorderView(
                model: model,
                onUse: { [weak self] c in self?.finish(c) },
                onCancel: { [weak self] in self?.finish(nil) }))
            w.center()
            NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: w,
                                                   queue: .main) { [weak self] _ in self?.finish(nil) }
            window = w
        }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        if monitor == nil {
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.flagsChanged, .keyDown, .keyUp]) { [weak self] e in
                self?.handle(e) ?? e
            }
        }
    }

    private func handle(_ e: NSEvent) -> NSEvent? {
        guard window?.isKeyWindow == true else { return e }
        let code = Int(e.keyCode)
        switch e.type {
        case .flagsChanged:
            var s = KeyState()
            s.modifiersChanged(raw: e.modifierFlags.rawValue, fn: e.modifierFlags.contains(.function))
            down = down.filter { !KeyCombo.isModifier($0) }.union(s.down)
        case .keyDown:
            if e.isARepeat { return nil }
            if e.keyCode == 36 && down.isEmpty && model.result != nil { return e }  // Return = "Use these keys"
            down.insert(code)
        case .keyUp:
            down.remove(code)
        default:
            return e
        }
        if !down.isEmpty {
            if peak.isEmpty { model.result = nil; model.error = nil }
            peak.formUnion(down)
            model.holding = peak.sorted().map { KeyCombo.keyName($0, sided: true) }.joined(separator: " + ")
        } else if !peak.isEmpty {
            model.holding = ""
            switch KeyCombo.fromRecorded(peak) {
            case .success(let c):
                model.result = c
                model.error = nil
            case .failure(let err):
                model.result = nil
                model.error = err.message
            }
            peak = []
        }
        return nil  // keys pressed here don't type or beep
    }

    private func finish(_ c: KeyCombo?) {
        guard monitor != nil else { return }  // already finished (closing the window also lands here)
        if let m = monitor { NSEvent.removeMonitor(m) }
        monitor = nil
        window?.orderOut(nil)
        onDone(c)
    }
}
