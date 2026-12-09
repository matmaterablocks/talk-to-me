import Foundation

/// The Mac app's settings, kept in ~/Library/Application Support/TalkToMe/config.json.
/// Same key names as the Windows app's config.json where the setting means the same thing.
public final class Settings {
    public static let defaults: [String: Any] = [
        // Keys you hold to talk: "ctrl_option" (Control+Option), "fn" (the Fn/Globe key), "right_option",
        // "right_command", or "custom" (the keys in custom_keys, recorded with Talk keys > Choose my own...).
        "hotkey": "ctrl_option",
        // Accurate (the default) is large-v3 turbo, but phrases under accurate_short_seconds go through Fast, the
        // small English model (well under a second on Apple silicon). Until Accurate's one-time download is done,
        // every take uses Fast. Switch any time with the menu or by adding Shift while you hold the talk keys.
        "speed": "accurate",
        "fast_model": "openai_whisper-small.en",
        "accurate_model": "openai_whisper-large-v3-v20240930_turbo_632MB",
        // Accurate mode sends phrases shorter than this through Fast; "full_accurate" turns that off.
        "accurate_short_seconds": 3.0,
        "full_accurate": false,
        // Double-tap the talk keys for hands-free: it listens until you press any key, then pastes where you
        // started talking. Esc throws the take away. The first tap must be shorter than min_hold_seconds
        // (those are dropped anyway), so a normal hold never waits for a second tap.
        "double_tap_handsfree": true,
        "double_tap_seconds": 0.5,
        // A single quick tap starts hands-free (no double tap needed).
        "tap_to_toggle": false,
        "tap_max_seconds": 0.35,
        "tap_limit_seconds": 300.0,      // a tapped-on take ends by itself after 5 minutes
        "min_hold_seconds": 0.25,
        "language": "en",
        "max_hint_chars": 500,
        "vocabulary": ["Claude", "Anthropic"],
        // Keep the microphone running so a word said just before you press isn't lost (pre-roll). Off by
        // default: macOS then shows its orange microphone dot all the time, which looks like listening.
        "keep_mic_ready": false,
        "preroll_ms": 400,
        "release_tail_ms": 200,
        "release_tail_smart": true,
        // Paste into the app you started talking in, even if you've switched apps since: it switches back,
        // pastes, and returns you to where you were. If that app has quit, the words go to the scratchpad.
        "paste_guard": true,
        "add_trailing_space": true,
        "remove_fillers": true,
        "fix_numbers": true,
        "voice_punctuation": true,
        "voice_formatting": true,
        "auto_numbered_lists": true,
        "rich_paste": true,
        "show_overlay": true,
        // Long takes: after this many seconds the pill shows the last words heard (a rough, quick pass; click the
        // pill for everything so far). Shown only: never pasted, saved or logged.
        "live_preview": true,
        "live_preview_after_seconds": 20.0,
        // Look for a newer version on GitHub (a small text file). It never installs anything by itself.
        "check_updates": true,
        "update_repo": "matmaterablocks/talk-to-me",
        "onboarded": false,
        "custom_keys": [String](),
        "last_version": "",
    ]

    public let url: URL
    private var values: [String: Any]
    private let lock = NSLock()

    public init(folder: URL) {
        url = folder.appendingPathComponent("config.json")
        var v = Self.defaults
        if let data = try? Data(contentsOf: url),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            for (k, x) in obj { v[k] = x }
        }
        values = v
        save()
    }

    public subscript(key: String) -> Any? {
        get { lock.lock(); defer { lock.unlock() }; return values[key] }
        set { lock.lock(); values[key] = newValue; lock.unlock(); save() }
    }

    public func bool(_ k: String) -> Bool { (self[k] as? Bool) ?? (Self.defaults[k] as? Bool) ?? false }
    public func double(_ k: String) -> Double {
        (self[k] as? NSNumber)?.doubleValue ?? (Self.defaults[k] as? NSNumber)?.doubleValue ?? 0
    }
    public func string(_ k: String) -> String { (self[k] as? String) ?? (Self.defaults[k] as? String) ?? "" }
    public func strings(_ k: String) -> [String] { (self[k] as? [String]) ?? (Self.defaults[k] as? [String]) ?? [] }

    public var textOptions: TextOptions {
        var o = TextOptions()
        o.removeFillers = bool("remove_fillers")
        o.fixNumbers = bool("fix_numbers")
        o.voicePunctuation = bool("voice_punctuation")
        o.voiceFormatting = bool("voice_formatting")
        o.autoNumberedLists = bool("auto_numbered_lists")
        o.richPaste = bool("rich_paste")
        return o
    }

    public func save() {
        lock.lock()
        let v = values
        lock.unlock()
        guard let data = try? JSONSerialization.data(withJSONObject: v, options: [.prettyPrinted, .sortedKeys]) else { return }
        try? data.write(to: url, options: .atomic)
    }
}
