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

/// A hosting view that takes the first click even though Talk To Me is never the active app.
final class ClickHostingView<V: View>: NSHostingView<V> {
    var onClick: (() -> Void)?
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) { onClick?() }
}

/// Panels that never become the key window, so clicking them leaves your typing where it was.
final class OverlayPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

/// The small "Listening" pill near the bottom of the screen. It never takes focus. It ignores clicks, except
/// while it shows a long take's words: then a click opens (or closes) the panel with everything heard so far.
final class Pill {
    let model = PillModel()
    private let panel: OverlayPanel
    private let preview = PreviewPanel()
    private var hideWork: DispatchWorkItem?
    private var previewText: String?
    var enabled = true

    init() {
        panel = OverlayPanel(contentRect: NSRect(x: 0, y: 0, width: 520, height: 64),
                             styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.level = .statusBar
        panel.ignoresMouseEvents = true
        panel.isReleasedWhenClosed = false
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        let host = ClickHostingView(rootView: PillView(model: model))
        panel.contentView = host
        host.onClick = { [weak self] in self?.togglePreview() }
        preview.onClick = { [weak self] in self?.preview.close() }
    }

    /// Call on the main thread. seconds: hide by itself after that long.
    func show(_ text: String, _ color: Color = Brand.coral, _ symbol: String = "\u{25CF}", seconds: Double? = nil,
              force: Bool = false) {
        guard enabled || force else { return }
        endPreview()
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

    /// Live preview: `line` (the last few words) in the pill, `full` in the panel a click on the pill opens.
    /// The pill stays where it is while you talk, so it doesn't jump around under the mouse.
    func showPreview(_ line: String, full: String, _ color: Color, _ symbol: String) {
        guard enabled else { return }
        hideWork?.cancel()
        let first = previewText == nil
        previewText = full
        model.text = line
        model.color = color
        model.symbol = symbol
        if first { place() }
        panel.ignoresMouseEvents = false
        panel.orderFrontRegardless()
        if preview.isOpen { preview.update(full, above: pillFrame) }
    }

    func flash(_ text: String, _ color: Color, _ symbol: String, seconds: Double = 1.8) {
        show(text, color, symbol, seconds: seconds, force: true)
    }

    func hide() {
        hideWork?.cancel()
        endPreview()
        panel.orderOut(nil)
    }

    private func endPreview() {
        previewText = nil
        panel.ignoresMouseEvents = true
        preview.close()
    }

    private func togglePreview() {
        guard let full = previewText else { return }
        if preview.isOpen { preview.close() } else { preview.open(full, above: pillFrame) }
    }

    /// Where the capsule itself is drawn (the window around it is wider and clear).
    private var pillFrame: NSRect {
        let f = panel.frame
        let w = min(panel.contentView?.fittingSize.width ?? f.width, f.width)
        return NSRect(x: f.midX - w / 2, y: f.minY, width: w, height: f.height)
    }

    private func place() {
        let mouse = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { NSMouseInRect(mouse, $0.frame, false) } ?? NSScreen.main
        guard let vf = screen?.visibleFrame else { return }
        panel.setFrameOrigin(NSPoint(x: vf.midX - panel.frame.width / 2, y: vf.minY + 28))
    }
}

/// Everything a long take has said so far, word-wrapped and scrollable, just above the pill. It follows the
/// newest words unless you've scrolled up. A click closes it. It never takes focus, and clicking it doesn't stop
/// a hands-free take.
final class PreviewPanel {
    private let panel: OverlayPanel
    private let scroll = NSScrollView()
    private let text = ClickTextView()
    var onClick: (() -> Void)?
    var isOpen: Bool { panel.isVisible }

    init() {
        panel = OverlayPanel(contentRect: NSRect(x: 0, y: 0, width: 480, height: 120),
                             styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.level = .statusBar
        panel.isReleasedWhenClosed = false
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]

        let back = NSView()
        back.wantsLayer = true
        back.layer?.backgroundColor = NSColor(red: 0x1f / 255, green: 0x1f / 255, blue: 0x1f / 255, alpha: 0.96).cgColor
        back.layer?.cornerRadius = 14
        back.layer?.borderWidth = 1
        back.layer?.borderColor = NSColor.white.withAlphaComponent(0.08).cgColor
        panel.contentView = back

        text.isEditable = false
        text.isSelectable = false
        text.drawsBackground = false
        text.textColor = .white
        text.font = .systemFont(ofSize: 13, weight: .regular)
        text.textContainerInset = NSSize(width: 0, height: 0)
        text.isVerticallyResizable = true
        text.isHorizontallyResizable = false
        text.autoresizingMask = [.width]
        text.textContainer?.widthTracksTextView = true
        text.onClick = { [weak self] in self?.onClick?() }

        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.scrollerStyle = .overlay
        scroll.autohidesScrollers = true
        scroll.documentView = text
        back.addSubview(scroll)
    }

    func open(_ full: String, above pill: NSRect) {
        layout(full, above: pill, toEnd: true)
        panel.orderFrontRegardless()
    }

    func update(_ full: String, above pill: NSRect) {
        layout(full, above: pill, toEnd: atEnd)
    }

    func close() { panel.orderOut(nil) }

    /// True when you haven't scrolled up from the newest words.
    private var atEnd: Bool {
        let visible = scroll.contentView.bounds
        return visible.maxY >= text.frame.height - 4
    }

    /// Sizes the panel to its text (at most half the screen's height) just above the pill.
    private func layout(_ full: String, above pill: NSRect, toEnd: Bool) {
        let keep = scroll.contentView.bounds.origin
        let pad: CGFloat = 14, width: CGFloat = 480
        let screen = NSScreen.screens.first { $0.frame.intersects(pill) } ?? NSScreen.main
        let vf = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        text.string = full
        text.frame = NSRect(x: 0, y: 0, width: width - 2 * pad, height: 10)
        if let lm = text.layoutManager, let tc = text.textContainer {
            lm.ensureLayout(for: tc)
            let h = ceil(lm.usedRect(for: tc).height)
            text.frame.size.height = h
        }
        let view = min(text.frame.height, max(60, vf.height / 2 - pill.height - 2 * pad))
        let frame = NSRect(x: max(vf.minX + 8, min(pill.midX - width / 2, vf.maxX - width - 8)),
                           y: pill.maxY + 6, width: width, height: view + 2 * pad)
        panel.setFrame(frame, display: false)
        scroll.frame = NSRect(x: pad, y: pad, width: width - 2 * pad, height: view)
        if toEnd {
            text.scroll(NSPoint(x: 0, y: max(0, text.frame.height - view)))
        } else {
            scroll.contentView.scroll(to: keep)
        }
        scroll.reflectScrolledClipView(scroll.contentView)
        panel.display()
    }
}

/// Read-only text that passes a click on (to close the panel) and takes the first click without focus.
final class ClickTextView: NSTextView {
    var onClick: (() -> Void)?
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) { onClick?() }
}
