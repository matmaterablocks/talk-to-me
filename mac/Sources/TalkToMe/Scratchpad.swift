import AppKit
import SwiftUI

final class ScratchModel: ObservableObject {
    @Published var text = ""
}

struct ScratchView: View {
    @ObservedObject var model: ScratchModel
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Hold the talk keys and Command (\u{2318}) to talk in here. Words also land here when you switch apps mid-dictation.")
                .font(.callout)
                .foregroundColor(.secondary)
            TextEditor(text: $model.text)
                .font(.system(size: 14))
                .frame(minHeight: 200)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.3)))
            HStack {
                Button("Clear") { model.text = "" }
                Spacer()
                if copied { Text("Copied").foregroundColor(.secondary) }
                Button("Copy all") {
                    Paster.put(model.text.trimmingCharacters(in: .whitespacesAndNewlines), html: nil)
                    copied = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { copied = false }
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(16)
        .frame(minWidth: 460, minHeight: 320)
    }
}

/// A notepad for dictating without pasting anywhere. Lives only in memory: closing the app clears it.
final class Scratchpad {
    let model = ScratchModel()
    private var window: NSWindow?

    func show(activate: Bool = true) {
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 520, height: 380),
                             styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
            w.title = "Talk To Me scratchpad"
            w.isReleasedWhenClosed = false
            w.contentView = NSHostingView(rootView: ScratchView(model: model))
            w.center()
            window = w
        }
        if activate {
            NSApp.activate(ignoringOtherApps: true)
            window?.makeKeyAndOrderFront(nil)
        } else {
            window?.orderFrontRegardless()  // don't take the keyboard away from the app you're in
        }
    }

    func append(_ text: String) {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        model.text = model.text.isEmpty ? t : model.text.trimmingCharacters(in: .newlines) + "\n\n" + t
        show(activate: false)
    }
}
