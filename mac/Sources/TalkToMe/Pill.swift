import AppKit
import SwiftUI

extension Color {
    init(hex: UInt32) {
        self.init(red: Double((hex >> 16) & 0xff) / 255, green: Double((hex >> 8) & 0xff) / 255,
                  blue: Double(hex & 0xff) / 255)
    }
}

enum Brand {
    static let coral = Color(hex: 0xff6a3d)       // the mic and the Listening dot (same as Windows)
    static let bolt = Color(hex: 0xffd84a)        // Fast mode
    static let blue = Color(hex: 0x3b82f6)        // Transcribing
    static let amber = Color(hex: 0xf5a524)       // Loading / a problem
    static let green = Color(hex: 0x22c55e)       // Done / scratchpad
    static let sky = Color(hex: 0x93c5fd)         // Updates
}

final class PillModel: ObservableObject {
    @Published var text = ""
    @Published var symbol = "\u{25CF}"
    @Published var color = Brand.coral
}

struct PillView: View {
    @ObservedObject var model: PillModel

    var body: some View {
        HStack(spacing: 8) {
            Text(model.symbol)
                .font(.system(size: 14, weight: .bold))
                .foregroundColor(model.color)
            Text(model.text)
                .font(.system(size: 13, weight: .medium))
                .foregroundColor(.white)
                .lineLimit(2)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(Capsule().fill(Color(hex: 0x1f1f1f).opacity(0.94)))
        .overlay(Capsule().stroke(Color.white.opacity(0.08), lineWidth: 1))
        .fixedSize()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The small "Listening" pill near the bottom of the screen. It never takes focus or clicks.
final class Pill {
    let model = PillModel()
    private let panel: NSPanel
    private var hideWork: DispatchWorkItem?
    var enabled = true

    init() {
        panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 520, height: 64),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.level = .statusBar
        panel.ignoresMouseEvents = true
        panel.isReleasedWhenClosed = false
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.contentView = NSHostingView(rootView: PillView(model: model))
    }

    /// Call on the main thread. seconds: hide by itself after that long.
    func show(_ text: String, _ color: Color = Brand.coral, _ symbol: String = "\u{25CF}", seconds: Double? = nil,
              force: Bool = false) {
        guard enabled || force else { return }
        model.text = text
        model.color = color
        model.symbol = symbol
        place()
        panel.orderFrontRegardless()
        hideWork?.cancel()
        if let s = seconds {
            let w = DispatchWorkItem { [weak self] in self?.panel.orderOut(nil) }
            hideWork = w
            DispatchQueue.main.asyncAfter(deadline: .now() + s, execute: w)
        }
    }

    func flash(_ text: String, _ color: Color, _ symbol: String, seconds: Double = 1.8) {
        show(text, color, symbol, seconds: seconds, force: true)
    }

    func hide() {
        hideWork?.cancel()
        panel.orderOut(nil)
    }

    private func place() {
        let mouse = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { NSMouseInRect(mouse, $0.frame, false) } ?? NSScreen.main
        guard let vf = screen?.visibleFrame else { return }
        panel.setFrameOrigin(NSPoint(x: vf.midX - panel.frame.width / 2, y: vf.minY + 28))
    }
}
