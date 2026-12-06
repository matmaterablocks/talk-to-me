import AppKit
import AVFoundation
import ServiceManagement
import SwiftUI

final class SetupModel: ObservableObject {
    @Published var mic: AVAuthorizationStatus = Recorder.permission
    @Published var trusted = Hotkey.trusted
    @Published var modelProgress: Double = 0     // 0..1 for the Fast model download
    @Published var modelReady = false
    @Published var modelError: String? = nil
    @Published var openAtLogin = SMAppService.mainApp.status == .enabled
    @Published var hotkeyLabel = "Control + Option (\u{2303}\u{2325})"
    @Published var justUpdated = false
    @Published var usesFn = false

    var allSet: Bool { mic == .authorized && trusted && modelReady }

    func refresh() {
        mic = Recorder.permission
        trusted = Hotkey.trusted
        openAtLogin = SMAppService.mainApp.status == .enabled
    }
}

struct SetupView: View {
    @ObservedObject var model: SetupModel
    var onDone: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 12) {
                Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 48, height: 48)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Talk To Me").font(.title2.bold())
                    Text("Hold a key, talk, let go. Your words appear where your cursor is.")
                        .foregroundColor(.secondary)
                }
            }
            step(done: model.mic == .authorized, title: "1. Microphone",
                 detail: model.mic == .denied || model.mic == .restricted
                    ? "Turned off for Talk To Me. Open settings and switch it on."
                    : "So Talk To Me can hear you while you hold the talk keys.") {
                if model.mic == .notDetermined {
                    Button("Allow microphone") { Recorder.requestPermission { _ in model.refresh() } }
                } else if model.mic != .authorized {
                    Button("Open settings") { Self.open("Privacy_Microphone") }
                }
            }
            step(done: model.trusted, title: "2. Accessibility",
                 detail: model.justUpdated && !model.trusted
                    ? "Talk To Me was just updated, and macOS turns this permission off after every update (the app "
                        + "isn't signed by Apple). It may still look switched on: in the list, switch Talk To Me off, then on again."
                    : "So Talk To Me can notice the talk keys and paste for you. In the list, switch on Talk To Me. "
                        + "If it's already on (from an older version), switch it off and on again. If it isn't in the list, "
                        + "click +, then pick Talk To Me in Applications.") {
                if !model.trusted {
                    Button("Open settings") {
                        Hotkey.askForTrust()
                        Self.open("Privacy_Accessibility")
                    }
                }
            }
            step(done: model.modelReady, title: "3. Speech model",
                 detail: model.modelError.map { "Couldn't download: \($0). Check the internet connection; it retries when you reopen this window." }
                    ?? (model.modelReady ? "Ready. It runs on this Mac; nothing you say leaves it."
                        : "A one-time download (about 500 MB). After that it works offline.")) {
                if !model.modelReady && model.modelError == nil {
                    ProgressView(value: model.modelProgress).frame(width: 120)
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("How to use it").font(.headline)
                Text("Hold \(model.hotkeyLabel), talk, then let go.")
                Text("Add Shift while holding to switch Fast / Accurate. Pick other talk keys, or choose your own, in the menu bar icon > Talk keys.")
                    .foregroundColor(.secondary)
                if model.usesFn {
                    Text("Using Fn: in System Settings > Keyboard, set \"Press \u{1F310} key to\" to \"Do Nothing\".")
                        .foregroundColor(.secondary)
                }
            }
            Toggle("Open Talk To Me when I log in", isOn: Binding(
                get: { model.openAtLogin },
                set: { on in
                    do {
                        if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
                    } catch {
                        Log.warn("Open at login: \(error.localizedDescription)")
                    }
                    model.refresh()
                }))
            HStack {
                Text("Privacy: speech is turned into text on this Mac. Nothing you say is saved or sent anywhere.")
                    .font(.footnote).foregroundColor(.secondary)
                Spacer()
                Button(model.allSet ? "Done" : "Close") { onDone() }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(24)
        .frame(width: 560)
    }

    @ViewBuilder
    func step<Accessory: View>(done: Bool, title: String, detail: String,
                               @ViewBuilder accessory: () -> Accessory) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: done ? "checkmark.circle.fill" : "circle")
                .font(.system(size: 20))
                .foregroundColor(done ? Brand.green : .secondary)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.headline)
                Text(detail).foregroundColor(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Spacer()
            accessory()
        }
    }

    static func open(_ pane: String) {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(pane)") {
            NSWorkspace.shared.open(url)
        }
    }
}

/// The setup window: microphone, Accessibility, speech model download. Opens on first start, whenever a
/// permission is missing, and when you open the app again while it's running.
final class Onboarding {
    let model = SetupModel()
    private var window: NSWindow?
    private var timer: Timer?

    func show() {
        model.refresh()
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 560),
                             styleMask: [.titled, .closable], backing: .buffered, defer: false)
            w.title = "Set up Talk To Me"
            w.isReleasedWhenClosed = false
            w.contentView = NSHostingView(rootView: SetupView(model: model) { [weak self] in self?.close() })
            w.center()
            window = w
        }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        timer?.invalidate()
        // Permissions are switched on in System Settings, so look again every second while this is open.
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            guard let self else { return }
            let before = self.model.trusted
            self.model.refresh()
            if self.model.trusted != before { NotificationCenter.default.post(name: .ttmTrustChanged, object: nil) }
            if self.window?.isVisible != true { self.timer?.invalidate() }
        }
    }

    func close() {
        timer?.invalidate()
        window?.orderOut(nil)
    }
}

extension Notification.Name {
    static let ttmTrustChanged = Notification.Name("TalkToMeTrustChanged")
}
