import AppKit
import ServiceManagement
import SwiftUI
import TalkToMeCore

/// The menu bar app: talk keys -> microphone -> Whisper -> text rules -> paste.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    let settings = Settings(folder: Paths.data)
    lazy var lists = PersonalLists(folder: Paths.data, starterWords: settings.strings("vocabulary"),
                                   maxHintChars: Int(settings.double("max_hint_chars")))
    let transcriber = Transcriber()
    let recorder = Recorder()
    let hotkey = Hotkey()
    let pill = Pill()
    let scratch = Scratchpad()
    let setup = Onboarding()
    let keyRecorder = KeyRecorder()
    let catcher = KeyCatcher()
    lazy var updater = Updater(repo: settings.string("update_repo"))
    var statusItem: NSStatusItem!

    // The take in progress.
    private var session = 0
    private var recording = false
    private var latched = false          // hands-free: listening after the keys were let go
    private var armed = false            // one quick tap so far: a second one soon after turns on hands-free
    private var latchedAt = Date()
    private var armTask: Task<Void, Never>?
    private var clickWatch: Any?
    private var toScratch = false
    private var pressedAt = Date()
    private var frontApp: pid_t?
    private var latchLimit: Task<Void, Never>?
    private var work: Task<Void, Never>?  // takes are turned into text one at a time, in order
    private var lastText: String?
    private var loadingAccurate = false
    private var live: LiveTake?          // long takes: pieces transcribed and words shown while you talk

    var fastModel: String { settings.string("fast_model") }
    var accurateModel: String { settings.string("accurate_model") }
    var isFast: Bool { settings.string("speed") != "accurate" }

    // ---------------------------------------------------------------- Start
    func applicationDidFinishLaunching(_ note: Notification) {
        Log.info("Talk To Me \(Paths.version) for Mac starting (macOS \(ProcessInfo.processInfo.operatingSystemVersionString))")
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        let menu = NSMenu()
        menu.delegate = self
        statusItem.menu = menu
        refreshIcon()

        pill.enabled = settings.bool("show_overlay")
        recorder.prerollSamples = AudioMath.sampleRate * Int(settings.double("preroll_ms")) / 1000
        recorder.keepReady = settings.bool("keep_mic_ready") && Recorder.permission == .authorized

        hotkey.combo = savedCombo()
        hotkey.onPress = { [weak self] f in self?.pressed(f) }
        hotkey.onRelease = { [weak self] in self?.released() }
        hotkey.onOtherKey = { [weak self] in self?.otherKey() }
        hotkey.onLooseKey = { [weak self] code, flags in self?.looseKey(code, flags) }
        hotkey.onModifierTap = { [weak self] in self?.stopHandsFree(cancel: false) }
        hotkey.onSpace = { [weak self] in self?.spaceWhileHeld() }
        catcher.onKey = { [weak self] code in self?.stopHandsFree(cancel: code == 53) }  // 53 = Esc
        hotkey.onShift = { [weak self] in self?.shiftWhileHeld() }
        hotkey.onCommand = { [weak self] in self?.commandWhileHeld() }
        hotkey.start()
        NotificationCenter.default.addObserver(forName: .ttmTrustChanged, object: nil, queue: .main) { [weak self] _ in
            // Key watching only works once Accessibility is on, so start it again then.
            MainActor.assumeIsolated {
                Log.info("Accessibility permission: \(Hotkey.trusted)")
                self?.hotkey.start()
            }
        }
        watchForTrust()
        setup.model.hotkeyLabel = hotkeyTitle
        setup.model.usesFn = hotkey.combo.families.contains(.fn)

        // Without an Apple Developer ID signature, macOS forgets the Accessibility permission each time the
        // app is updated, so after an update Setup says exactly what to do.
        let last = settings.string("last_version")
        if !last.isEmpty && last != Paths.version && !Hotkey.trusted {
            Log.info("Updated from \(last) to \(Paths.version); Accessibility needs switching on again")
            setup.model.justUpdated = true
            setup.show()
        }
        settings["last_version"] = Paths.version

        if !settings.bool("onboarded") || Recorder.permission != .authorized || !Hotkey.trusted {
            setup.show()
        }
        loadModels()
        if settings.bool("check_updates") {
            updater.onChange = { [weak self] in
                self?.refreshIcon()
                if let n = self?.updater.newer {
                    self?.pill.flash("Talk To Me \(n) is available (menu bar icon)", Brand.sky, "\u{21BB}", seconds: 4)
                }
            }
            updater.start()
        }
    }

    /// Until Accessibility is switched on, look every 2 s; once it is, start watching the talk keys (macOS
    /// doesn't tell apps when that permission changes).
    private func watchForTrust() {
        guard !Hotkey.trusted else { return }
        Task { @MainActor [weak self] in
            while !Hotkey.trusted {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
            }
            Log.info("Accessibility switched on")
            self?.hotkey.start()
            self?.setup.model.refresh()
            self?.pill.flash("All set. Hold \(self?.hotkey.label ?? "") to talk", Brand.green, "\u{2713}", seconds: 3)
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        setup.show()  // opening the app again while it runs brings up Setup
        return true
    }

    private func loadModels() {
        let fast = fastModel
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.transcriber.load(fast) { p in
                    Task { @MainActor in self.setup.model.modelProgress = p }
                }
                await MainActor.run {
                    self.setup.model.modelReady = true
                    self.setup.model.modelError = nil
                    if !self.settings.bool("onboarded") && self.setup.model.allSet { self.settings["onboarded"] = true }
                    self.refreshIcon()
                }
                // First start on Accurate: say that Fast works while Accurate's one-time download runs.
                if !self.isFast { await self.loadAccurate(announce: !Transcriber.isDownloaded(self.accurateModel)) }
            } catch {
                Log.error("Couldn't load \(fast): \(error.localizedDescription)")
                await MainActor.run {
                    self.setup.model.modelError = error.localizedDescription
                    self.pill.flash("Speech model didn't download. Check the internet and reopen Talk To Me.",
                                    Brand.amber, "!", seconds: 6)
                }
            }
        }
    }

    private func loadAccurate(announce: Bool) async {
        let name = accurateModel
        if await transcriber.isLoaded(name) { return }
        await MainActor.run {
            loadingAccurate = true
            if announce {
                let first = !Transcriber.isDownloaded(name)
                pill.flash(first ? "Getting Accurate ready (one-time 630 MB download). Fast works meanwhile."
                                 : "Loading Accurate...", Brand.amber, "\u{2193}", seconds: 4)
            }
        }
        do {
            try await transcriber.load(name)
            await MainActor.run {
                loadingAccurate = false
                if announce { pill.flash("Accurate mode ready", Brand.coral, "\u{25CF}") }
            }
        } catch {
            Log.error("Couldn't load \(name): \(error.localizedDescription)")
            await MainActor.run {
                loadingAccurate = false
                pill.flash("Accurate model didn't load; staying on Fast", Brand.amber, "!", seconds: 4)
            }
        }
    }

    // ---------------------------------------------------------------- Talk keys
    private func listeningStyle() -> (Color, String) {
        if toScratch { return (Brand.green, "\u{270E}") }
        return isFast ? (Brand.bolt, "\u{26A1}") : (Brand.coral, "\u{25CF}")
    }

    private func pressed(_ extras: Set<KeyCombo.Family>) {
        if latched {
            if armed {
                goHandsFree()  // second quick tap
            } else if Date().timeIntervalSince(latchedAt) < settings.double("double_tap_seconds") {
                // A double tap with tap-to-toggle on: stay on.
            } else {
                stopHandsFree(cancel: false)  // tapped again: done talking
            }
            return
        }
        if extras.contains(.shift) { shiftWhileHeld(); return }
        guard Recorder.permission == .authorized else { setup.show(); return }
        guard setup.model.modelReady else {
            pill.flash("Getting the speech model ready...", Brand.amber, "\u{2193}")
            return
        }
        session += 1
        pressedAt = Date()
        toScratch = extras.contains(.command)
        frontApp = NSWorkspace.shared.frontmostApplication?.processIdentifier
        do {
            try recorder.begin()
        } catch {
            Log.error("Microphone: \(error.localizedDescription)")
            pill.flash("No microphone found", Brand.amber, "!", seconds: 3)
            return
        }
        recording = true
        let (c, s) = listeningStyle()
        pill.show(toScratch ? "Listening \u{2192} scratchpad" : "Listening", c, s)
        startLive()
    }

    /// Long takes: transcribe in pieces while you talk, and (after 20 s) show the words in the pill.
    private func startLive() {
        live?.stop()
        let useFast = isFast, fast = fastModel, accurate = accurateModel
        let transcriber = self.transcriber
        lists.refresh()
        let take = LiveTake(recorder: recorder, transcriber: transcriber, options: .init(
            pieceModel: { useFast ? fast : (await transcriber.isLoaded(accurate) ? accurate : fast) },
            fastModel: fast,
            hint: lists.hint,
            language: settings.string("language"),
            preview: settings.bool("live_preview") && settings.bool("show_overlay"),
            previewAfter: settings.double("live_preview_after_seconds")))
        let s0 = session
        take.onPreview = { [weak self] line, full in
            guard let self, self.recording, self.session == s0 else { return }
            let (c, s) = self.listeningStyle()
            self.pill.showPreview(line, full: full, c, s)
        }
        live = take
        take.start()
    }

    private func released() {
        guard recording, !latched else { return }
        let held = Date().timeIntervalSince(pressedAt)
        let tapMax = settings.double("tap_max_seconds"), minHold = settings.double("min_hold_seconds")
        if settings.bool("tap_to_toggle") && held < tapMax {
            latched = true
            latchedAt = Date()
            goHandsFree()
            return
        }
        if held < minHold {
            if settings.bool("double_tap_handsfree") && held < min(tapMax, minHold) {
                // Too short to be speech anyway: wait a moment for a second tap (hands-free) before dropping it.
                latched = true
                armed = true
                latchedAt = Date()
                let s0 = session
                let wait = settings.double("double_tap_seconds")
                armTask?.cancel()
                armTask = Task { @MainActor [weak self] in
                    try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
                    guard let self, !Task.isCancelled, self.armed, self.session == s0 else { return }
                    self.cancel()
                }
                return
            }
            cancel()  // too short to be speech
            return
        }
        finish(session)
    }

    /// Hands-free: keeps listening with no keys held until any key (pastes), Esc (cancels), the talk keys
    /// again, or the time limit.
    private func goHandsFree() {
        armed = false
        armTask?.cancel()
        latched = true
        let (c, s) = listeningStyle()
        pill.show(toScratch ? "Hands-free \u{2192} scratchpad" : "Hands-free \u{2014} any key or click stops", c, s)
        catcher.passCodes = hotkey.combo.keyCodes
        if !catcher.start() { Log.info("Hands-free: couldn't catch the stop key; it will also reach the app") }
        Log.info("Hands-free on")
        if clickWatch == nil {
            clickWatch = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self] _ in
                MainActor.assumeIsolated { self?.stopHandsFree(cancel: false) }
            }
        }
        let s0 = session
        let limit = settings.double("tap_limit_seconds")
        latchLimit?.cancel()
        latchLimit = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(limit * 1_000_000_000))
            guard let self, !Task.isCancelled, self.latched, self.session == s0 else { return }
            Log.info("Hands-free take reached the time limit")
            self.stopHandsFree(cancel: false)
        }
    }

    private func stopWatchingClicks() {
        if let w = clickWatch { NSEvent.removeMonitor(w) }
        clickWatch = nil
    }

    /// Talk keys + Space: straight into hands-free.
    private func spaceWhileHeld() {
        guard recording, !latched, settings.bool("double_tap_handsfree") else { return }
        latched = true
        latchedAt = Date()
        goHandsFree()
    }

    private func stopHandsFree(cancel dropIt: Bool) {
        guard recording, latched, !armed else { return }
        latched = false
        latchLimit?.cancel()
        catcher.stop()
        stopWatchingClicks()
        Log.info(dropIt ? "Hands-free take cancelled" : "Hands-free take stopped")
        if dropIt { cancel() } else { finish(session) }
    }

    /// A key while no talk keys are held. Only matters during hands-free when the catcher couldn't run.
    private func looseKey(_ code: Int, _ flags: NSEvent.ModifierFlags) {
        guard recording, latched, !armed, !catcher.active else { return }
        if !flags.intersection([.command, .control, .option]).isEmpty { return }  // a shortcut: keep listening
        stopHandsFree(cancel: code == 53)
    }

    /// A normal key while the talk keys are held: it was a shortcut (like Control-Option-arrow).
    /// After a second of talking, though, keep the words: they go to the scratchpad instead of being lost.
    private func otherKey() {
        guard recording, !latched else { return }
        if Date().timeIntervalSince(pressedAt) > 1.0 {
            toScratch = true
            finish(session, tail: false)
        } else {
            cancel()
        }
    }

    private func shiftWhileHeld() {
        if recording && !latched { cancel() }
        setSpeed(isFast ? "accurate" : "fast")
    }

    private func commandWhileHeld() {
        guard recording, !latched, !toScratch else { return }
        toScratch = true
        let (c, s) = listeningStyle()
        pill.show("Listening \u{2192} scratchpad", c, s)
    }

    private func cancel() {
        recording = false
        live?.stop()
        live = nil
        latched = false
        armed = false
        armTask?.cancel()
        latchLimit?.cancel()
        catcher.stop()
        stopWatchingClicks()
        _ = recorder.end()
        pill.hide()
    }

    // ---------------------------------------------------------------- Turning a take into text
    private func finish(_ s: Int, tail: Bool = true) {
        guard recording, s == session else { return }
        recording = false
        let tRelease = Date()
        let tailMs = tail ? settings.double("release_tail_ms") : 0
        let smart = settings.bool("release_tail_smart")
        let scratchTake = toScratch
        let target = frontApp
        let prior = work
        let opts = settings.textOptions
        let fast = fastModel, accurate = accurateModel
        let useFast = isFast
        let fullAccurate = settings.bool("full_accurate")
        let shortSeconds = settings.double("accurate_short_seconds")
        let language = settings.string("language")
        let guardPaste = settings.bool("paste_guard")
        let trailingSpace = settings.bool("add_trailing_space")
        let liveTake = live
        live = nil
        liveTake?.stop()  // nothing new starts during the release tail; a preview in flight is called off
        pill.show("Transcribing", Brand.blue, "\u{25CF}")

        work = Task { [weak self] in
            guard let self else { return }
            // Release tail: people let go before the last word is quite finished, so keep listening a moment.
            // Smart tail: skip that wait when you'd already stopped talking.
            var skipped = false
            if tailMs > 0 {
                let first = min(80.0, tailMs)
                try? await Task.sleep(nanoseconds: UInt64(first * 1_000_000))
                if smart && AudioMath.quietAtRelease(self.recorder.snapshot()) {
                    skipped = true
                } else if tailMs > first {
                    try? await Task.sleep(nanoseconds: UInt64((tailMs - first) * 1_000_000))
                }
            }
            let whole = self.recorder.end()
            // A long take: the pieces already transcribed while you talked; only the rest is left to do.
            var early: [String] = [], committed = 0
            if let liveTake { (early, committed) = await liveTake.result() }
            let audio = committed > 0 ? Array(whole[min(committed, whole.count)...]) : whole
            await prior?.value
            let seconds = Double(whole.count) / Double(AudioMath.sampleRate)
            let silent = AudioMath.peak(audio) < 0.01
            if silent && early.isEmpty {
                Log.info(String(format: "%.1f s of silence, nothing to type", seconds))
                await MainActor.run { self.pill.hide() }
                return
            }
            var model = useFast ? fast : accurate
            if !useFast {
                let accurateReady = await self.transcriber.isLoaded(accurate)
                if !accurateReady || (!fullAccurate && seconds < shortSeconds) { model = fast }
            }
            self.lists.refresh()
            let t0 = Date()
            let raw: String
            do {
                var last = ""
                if !silent {
                    last = try await self.transcriber.transcribe(audio, model: model, hint: self.lists.hint,
                                                                 earlier: LongTake.context(early), language: language)
                }
                raw = (early + [last]).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                    .joined(separator: " ")
            } catch {
                Log.error("Transcribing failed: \(error.localizedDescription)")
                await MainActor.run { self.pill.flash("Couldn't transcribe that", Brand.amber, "!", seconds: 2.5) }
                return
            }
            let tText = Date()
            if TextPipeline.isJunk(raw, seconds: seconds, hint: self.lists.hint) {
                Log.info(String(format: "%.1f s audio: nothing heard", seconds))
                await MainActor.run { self.pill.hide() }
                return
            }
            let out = TextPipeline.process(raw, opts, fix: self.lists.fix)
            guard !out.text.isEmpty else {
                await MainActor.run { self.pill.hide() }
                return
            }
            await MainActor.run { self.lastText = out.text }
            let how = await self.deliver(out.text, html: out.html, scratchTake: scratchTake,
                                         target: guardPaste ? target : nil, trailingSpace: trailingSpace)
            await MainActor.run {
                // Timings only; what you said is never written down.
                Log.info(String(format: "%.1f s audio (%@%@%@) -> text %.2f s after release (whisper %.2f s), %d chars, %@",
                                seconds, model, skipped ? ", tail skipped" : "",
                                early.isEmpty ? "" : ", \(early.count) early pieces", tText.timeIntervalSince(tRelease),
                                tText.timeIntervalSince(t0), out.text.count, how))
            }
        }
    }

    /// Puts the words where you started talking. If you've switched apps since, it switches back, pastes and
    /// returns you; if that app has quit (or won't come forward), the words go to the scratchpad.
    private func deliver(_ text: String, html: String?, scratchTake: Bool, target: pid_t?,
                         trailingSpace: Bool) async -> String {
        if scratchTake {
            scratch.append(text)
            pill.flash("Added to the scratchpad", Brand.green, "\u{270E}", seconds: 1.2)
            return "scratchpad"
        }
        var back: NSRunningApplication?
        if let target, let front = NSWorkspace.shared.frontmostApplication, front.processIdentifier != target {
            guard await bringForward(target) else {
                scratch.append(text)
                pill.flash("That app has closed, so it's in the scratchpad", Brand.green, "\u{270E}", seconds: 2.5)
                return "scratchpad (app gone)"
            }
            back = front
        }
        var t = text
        if trailingSpace && !t.hasSuffix("\n") && !t.hasSuffix(" ") { t += " " }
        var how = back == nil ? "pasted" : "pasted back in the app you started in"
        if Paster.paste(t, html: html) {
            pill.hide()
        } else {
            pill.flash("Copied. Press \u{2318}V to paste (turn on Accessibility to paste for you)",
                       Brand.amber, "!", seconds: 4)
            how = "clipboard (no Accessibility)"
        }
        if let back, !back.isTerminated {
            try? await Task.sleep(nanoseconds: 400_000_000)  // let the app take the paste first
            _ = await bringForward(back.processIdentifier)
        }
        return how
    }

    /// Brings an app to the front (its last focused text field comes back with it). False if it's gone.
    private func bringForward(_ pid: pid_t) async -> Bool {
        guard let app = NSRunningApplication(processIdentifier: pid), !app.isTerminated else { return false }
        let ax = AXUIElementCreateApplication(pid)
        AXUIElementSetAttributeValue(ax, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        app.activate()
        for _ in 0..<50 {
            if NSWorkspace.shared.frontmostApplication?.processIdentifier == pid {
                try? await Task.sleep(nanoseconds: 50_000_000)  // let it settle before the paste lands
                return true
            }
            try? await Task.sleep(nanoseconds: 10_000_000)
        }
        Log.info("Couldn't bring the app you started in back to the front")
        return false
    }

    // ---------------------------------------------------------------- Speed
    private func setSpeed(_ speed: String) {
        settings["speed"] = speed
        refreshIcon()
        if speed == "fast" {
            pill.flash("Fast mode", Brand.bolt, "\u{26A1}")
        } else {
            Task { [weak self] in
                guard let self else { return }
                if await self.transcriber.isLoaded(self.accurateModel) {
                    await MainActor.run { self.pill.flash("Accurate mode", Brand.coral, "\u{25CF}") }
                } else {
                    await self.loadAccurate(announce: true)
                }
            }
        }
    }

    // ---------------------------------------------------------------- Menu bar
    func refreshIcon() {
        guard let button = statusItem?.button else { return }
        let symbol = updater.newer != nil ? "mic.badge.plus" : "mic.fill"
        let img = NSImage(systemSymbolName: symbol, accessibilityDescription: "Talk To Me")
        img?.isTemplate = true
        button.image = img
        button.title = isFast ? "\u{26A1}" : ""
        button.imagePosition = .imageLeading
        button.toolTip = "Talk To Me \(Paths.version): hold \(hotkey.label) to talk"
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let head = NSMenuItem(title: setup.model.modelReady ? "Hold \(hotkey.label), talk, let go"
                                                            : "Getting the speech model ready...", action: nil, keyEquivalent: "")
        head.isEnabled = false
        menu.addItem(head)
        if Recorder.permission != .authorized || !Hotkey.trusted {
            menu.addItem(item("Finish setup (permissions needed)...") { [weak self] in self?.setup.show() })
        }
        if let n = updater.newer {
            menu.addItem(item("Download version \(n)...") { [weak self] in self?.downloadUpdate() })
        }
        menu.addItem(.separator())

        menu.addItem(check("Fast", isFast) { [weak self] in self?.setSpeed("fast") })
        menu.addItem(check(loadingAccurate ? "Accurate (getting ready...)" : "Accurate", !isFast) { [weak self] in
            self?.setSpeed("accurate")
        })
        let hint = NSMenuItem(title: "Add Shift while holding to switch", action: nil, keyEquivalent: "")
        hint.isEnabled = false
        menu.addItem(hint)
        menu.addItem(.separator())

        menu.addItem(item("Open scratchpad") { [weak self] in self?.scratch.show() })
        menu.addItem(item("Fix a word...") { [weak self] in
            guard let self else { return }
            FixWord.ask(lists: self.lists, lastText: self.lastText)
        })
        menu.addItem(item("My word list...") { [weak self] in
            guard let self else { return }
            NSWorkspace.shared.open(self.lists.wordsURL)
        })
        menu.addItem(item("My fixes...") { [weak self] in
            guard let self else { return }
            NSWorkspace.shared.open(self.lists.fixesURL)
        })

        let keys = NSMenu()
        let custom = settings.string("hotkey") == "custom"
        for p in Hotkey.presets {
            keys.addItem(check(p.title, !custom && hotkey.combo == p.combo) { [weak self] in
                self?.setHotkey(p.id, p.combo)
            })
        }
        keys.addItem(.separator())
        keys.addItem(check(custom ? "My own: \(hotkey.label)  (change...)" : "Choose my own...", custom) { [weak self] in
            self?.chooseOwnKeys()
        })
        menu.addItem(submenu("Talk keys", keys))

        let more = NSMenu()
        more.addItem(toggle("Full accurate (never use Fast for short phrases)", "full_accurate"))
        more.addItem(toggle("Double-tap talk keys for hands-free", "double_tap_handsfree"))
        more.addItem(toggle("Single tap for hands-free", "tap_to_toggle"))
        more.addItem(toggle("Catch first words (keeps the mic on)", "keep_mic_ready") { [weak self] on in
            self?.recorder.keepReady = on
        })
        more.addItem(check("Catch last words", settings.double("release_tail_ms") > 0) { [weak self] in
            guard let self else { return }
            self.settings["release_tail_ms"] = self.settings.double("release_tail_ms") > 0 ? 0 : 200
        })
        more.addItem(toggle("Paste back where I started talking", "paste_guard"))
        more.addItem(.separator())
        more.addItem(toggle("Voice formatting (lists, bold)", "voice_formatting"))
        more.addItem(toggle("Voice punctuation (\"comma\", \"open paren\")", "voice_punctuation"))
        more.addItem(toggle("Remove um and uh", "remove_fillers"))
        more.addItem(toggle("Rich text lists in Mail, Pages, Docs", "rich_paste"))
        more.addItem(toggle("Show the Listening pill", "show_overlay") { [weak self] on in self?.pill.enabled = on })
        more.addItem(toggle("Show words as I talk (takes over 20 s)", "live_preview"))
        more.addItem(.separator())
        more.addItem(check("Open at login", SMAppService.mainApp.status == .enabled) { [weak self] in
            do {
                if SMAppService.mainApp.status == .enabled {
                    try SMAppService.mainApp.unregister()
                } else {
                    try SMAppService.mainApp.register()
                }
            } catch {
                Log.warn("Open at login: \(error.localizedDescription)")
                self?.pill.flash("Couldn't change Open at login", Brand.amber, "!", seconds: 2.5)
            }
        })
        more.addItem(toggle("Check for updates", "check_updates"))
        more.addItem(item("Setup and permissions...") { [weak self] in self?.setup.show() })
        more.addItem(item("Show log file") { NSWorkspace.shared.activateFileViewerSelecting([Log.url]) })
        menu.addItem(submenu("More settings", more))

        let voice = NSMenu()
        for (say, does) in Self.voiceHints {
            let i = NSMenuItem(title: "\(say)  \u{2192}  \(does)", action: nil, keyEquivalent: "")
            i.isEnabled = false
            voice.addItem(i)
        }
        menu.addItem(submenu("Voice commands", voice))
        menu.addItem(.separator())
        menu.addItem(item("Check for updates") { [weak self] in
            guard let self else { return }
            self.pill.flash("Checking for updates...", Brand.sky, "\u{21BB}", seconds: 15)
            self.updater.check(manual: true) { latest in
                if latest == nil {
                    self.pill.flash("Couldn't reach the update server", Brand.amber, "!", seconds: 3)
                } else if let n = self.updater.newer {
                    self.pill.flash("Version \(n) is available", Brand.sky, "\u{21BB}", seconds: 3)
                    self.downloadUpdate()
                } else {
                    self.pill.flash("Talk To Me is up to date (version \(Paths.version))", Brand.green, "\u{2713}", seconds: 2.5)
                }
            }
        })
        let about = NSMenuItem(title: "Talk To Me \(Paths.version)", action: nil, keyEquivalent: "")
        about.isEnabled = false
        menu.addItem(about)
        menu.addItem(item("Quit Talk To Me") { NSApp.terminate(nil) })
    }

    /// The download, plus the steps an unsigned app needs after an update.
    private func downloadUpdate() {
        guard let n = updater.newer else { return }
        updater.download()
        NSApp.activate(ignoringOtherApps: true)
        let a = NSAlert()
        a.messageText = "Installing Talk To Me \(n)"
        a.informativeText = """
        1. Quit Talk To Me, then drag the new one into Applications (Replace).
        2. Open it. If blocked: Privacy & Security > Open Anyway.
        3. Switch Accessibility off and on for Talk To Me.
        """
        a.addButton(withTitle: "OK")
        a.runModal()
    }

    static let voiceHints: [(String, String)] = [
        ("\"new line\" / \"new paragraph\"", "line breaks"),
        ("\"bullet list\" ... \"end list\"", "bulleted list"),
        ("\"bullet\" before each item", "one bullet per item"),
        ("\"numbered list\" ... \"end list\"", "1. 2. 3. list"),
        ("\"first\" ... \"second\" ... \"third\"", "1. 2. 3. list"),
        ("\"bold\" ... \"end bold\"", "bold text"),
        ("\"open paren\" ... \"close paren\"", "( )"),
        ("\"open quote\" ... \"close quote\"", "\" \""),
        ("\"semicolon\" / \"colon\"", "; :"),
        ("\"dash\" / \"hyphen\"", "\u{2014} -"),
        ("\"question mark\" / \"comma\" / \"period\"", "? , ."),
    ]

    private func savedCombo() -> KeyCombo {
        let id = settings.string("hotkey")
        if id == "custom", let c = KeyCombo(stored: settings.strings("custom_keys")) { return c }
        return Hotkey.presets.first { $0.id == id }?.combo ?? .controlOption
    }

    /// "Control + Option (⌃⌥)" for a ready-made choice, just the keys for your own.
    private var hotkeyTitle: String {
        let id = settings.string("hotkey")
        return Hotkey.presets.first { $0.id == id }?.title ?? hotkey.label
    }

    private func setHotkey(_ id: String, _ c: KeyCombo) {
        settings["hotkey"] = id
        if id == "custom" { settings["custom_keys"] = c.stored }
        hotkey.combo = c
        hotkey.start()
        setup.model.hotkeyLabel = hotkeyTitle
        let fn = c.families.contains(.fn)
        setup.model.usesFn = fn
        refreshIcon()
        Log.info("Talk keys: \(c.label)")
        pill.flash("Hold \(c.label) to talk", Brand.coral, "\u{25CF}", seconds: 2.5)
        if fn { setup.show() }  // explains the one System Settings change Fn needs
    }

    private func chooseOwnKeys() {
        hotkey.paused = true
        keyRecorder.onDone = { [weak self] c in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.hotkey.paused = false
                self.hotkey.start()
                if let c { self.setHotkey("custom", c) }
            }
        }
        keyRecorder.show()
    }

    // Menu helpers. Each item runs a closure.
    private final class Action: NSObject {
        let run: @MainActor () -> Void
        init(_ run: @escaping @MainActor () -> Void) { self.run = run }
        @objc func fire() { MainActor.assumeIsolated { run() } }
    }

    private func item(_ title: String, _ run: @escaping @MainActor () -> Void) -> NSMenuItem {
        let a = Action(run)
        let i = NSMenuItem(title: title, action: #selector(Action.fire), keyEquivalent: "")
        i.target = a
        i.representedObject = a  // keeps the action alive as long as the item
        return i
    }

    private func check(_ title: String, _ on: Bool, _ run: @escaping @MainActor () -> Void) -> NSMenuItem {
        let i = item(title, run)
        i.state = on ? .on : .off
        return i
    }

    private func toggle(_ title: String, _ key: String, _ then: (@MainActor (Bool) -> Void)? = nil) -> NSMenuItem {
        check(title, settings.bool(key)) { [weak self] in
            guard let self else { return }
            let on = !self.settings.bool(key)
            self.settings[key] = on
            then?(on)
        }
    }

    private func submenu(_ title: String, _ sub: NSMenu) -> NSMenuItem {
        let i = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        i.submenu = sub
        return i
    }
}
