import AppKit

/// During a hands-free take, the first ordinary key press stops it. This catches that one key press so it
/// doesn't also type into the app you're in. Shortcuts (with Command, Control or Option) and the talk keys
/// pass straight through, and nothing is caught outside a hands-free take: the catcher is only switched on
/// while one is listening, and switched off again once the caught key comes back up.
@MainActor
final class KeyCatcher {
    var onKey: @MainActor (Int) -> Void = { _ in }
    var passCodes: Set<Int> = []        // F-keys that are part of the talk keys
    private var port: CFMachPort?
    private var source: CFRunLoopSource?
    private var armed = false
    private var swallowUp: Int64 = -1

    /// False when macOS didn't allow it (no Accessibility): the stop key then also reaches the app.
    @discardableResult
    func start() -> Bool {
        armed = true
        if port != nil { return true }
        let mask = (1 << CGEventType.keyDown.rawValue) | (1 << CGEventType.keyUp.rawValue)
        guard let p = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
                                        eventsOfInterest: CGEventMask(mask), callback: keyCatcherCallback,
                                        userInfo: Unmanaged.passUnretained(self).toOpaque()) else {
            armed = false
            return false
        }
        port = p
        source = CFMachPortCreateRunLoopSource(nil, p, 0)
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        CGEvent.tapEnable(tap: p, enable: true)
        return true
    }

    var active: Bool { armed && port != nil }

    func stop() {
        armed = false
        if swallowUp < 0 { remove() }  // otherwise wait for the caught key's key-up
    }

    private func remove() {
        guard let p = port else { return }
        CGEvent.tapEnable(tap: p, enable: false)
        if let s = source { CFRunLoopRemoveSource(CFRunLoopGetMain(), s, .commonModes) }
        CFMachPortInvalidate(p)
        port = nil
        source = nil
        swallowUp = -1
    }

    /// True = keep this key press from the app.
    fileprivate func handle(_ type: CGEventType, _ event: CGEvent) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let p = port { CGEvent.tapEnable(tap: p, enable: true) }
            return false
        }
        let code = event.getIntegerValueField(.keyboardEventKeycode)
        if type == .keyUp {
            guard code == swallowUp else { return false }
            swallowUp = -1
            if !armed { DispatchQueue.main.async { [weak self] in if self?.armed == false { self?.remove() } } }
            return true
        }
        guard type == .keyDown, armed, swallowUp < 0 else { return false }
        if event.getIntegerValueField(.keyboardEventAutorepeat) != 0 { return false }
        if passCodes.contains(Int(code)) { return false }
        if !event.flags.intersection([.maskCommand, .maskControl, .maskAlternate]).isEmpty { return false }
        armed = false
        swallowUp = code
        let k = Int(code)
        DispatchQueue.main.async { [weak self] in self?.onKey(k) }
        return true
    }
}

private func keyCatcherCallback(proxy: CGEventTapProxy, type: CGEventType, event: CGEvent,
                                refcon: UnsafeMutableRawPointer?) -> Unmanaged<CGEvent>? {
    guard let refcon else { return Unmanaged.passUnretained(event) }
    let me = Unmanaged<KeyCatcher>.fromOpaque(refcon).takeUnretainedValue()
    // The tap's run loop source is on the main run loop, so this runs on the main thread.
    let swallow = MainActor.assumeIsolated { me.handle(type, event) }
    return swallow ? nil : Unmanaged.passUnretained(event)
}
