# Talk To Me for Mac

Hold **Control + Option** (⌃⌥), talk, let go: your words are typed where your cursor is.
Same idea, same text rules and same word list / fixes files as the Windows app; built natively for macOS.

- Speech to text runs **on the Mac**, on Apple's Neural Engine, with [WhisperKit](https://github.com/argmaxinc/argmax-oss-swift).
  The only things it ever downloads are the speech model (once) and a tiny version file to see if there's an update.
- **Nothing you say is stored.** No recordings, no text in the log (the log has timings only). The words go on the
  clipboard just long enough to paste, marked so clipboard managers skip them and kept off Universal Clipboard,
  then whatever you had copied is put back.
- Needs macOS 14 (Sonoma) or later. Apple silicon (M1 or newer) recommended; Intel Macs work, more slowly.

## Install

1. Download `TalkToMe-Mac.dmg` from the [latest release](https://github.com/matmaterablocks/talk-to-me/releases/latest),
   open it and drag **Talk To Me** into **Applications**.
2. Open it from Applications. The app isn't signed by Apple (that needs a paid Apple Developer ID), so macOS
   says it can't check it: click **Done**, then open **System Settings > Privacy & Security**, scroll down to
   "Talk To Me was blocked" and click **Open Anyway**.
3. The Setup window asks for two permissions and downloads the speech model (about 500 MB, once):
   - **Microphone**: so it can hear you while you hold the keys.
   - **Accessibility**: so it can notice the talk keys and paste. Switch Talk To Me on in the list.

A microphone icon appears in the menu bar. That menu has everything: Fast / Accurate, talk keys, scratchpad,
word list, fixes, settings.

## Using it

| Do this | To |
|---|---|
| Hold ⌃⌥, talk, let go | type what you said |
| Add Shift while holding | switch Fast / Accurate |
| Add Command while holding | talk into the scratchpad instead |
| Press any other key while holding | cancel (it was a shortcut) |
| Double-tap ⌃⌥, or ⌃⌥ + Space | hands-free: talk with no keys held; any key or a click pastes (Esc cancels) |

Words always go where you started talking. If you switch apps mid-take, Talk To Me switches back, pastes,
and returns you to the app you were in; only if that app has quit do the words go to the scratchpad.
Shortcuts (with ⌘, ⌃ or ⌥) don't stop a hands-free take, so you can switch apps while it listens.

Talk keys can be changed to **Fn / Globe**, **right Option** or **right Command** in the menu, or to keys of
your own: **Talk keys > Choose my own...**, then hold the keys you want (any modifier keys, alone or together,
plus at most one F-key). Shift and Command keep their extra jobs unless they're part of your keys.
Voice commands ("new line", "bullet list ... end list", "bold ... end bold", "comma", "open paren" ...)
are listed in the menu under Voice commands.

**Fast** (small English model) is well under a second after you let go on Apple silicon.
**Accurate** (Whisper large-v3 turbo, a one-time 630 MB download when you first pick it) is slower; short
phrases still go through Fast unless you turn on More settings > Full accurate.

Files: settings, `words.txt` and `fixes.txt` are in `~/Library/Application Support/TalkToMe`;
the log is `~/Library/Logs/TalkToMe/talktome.log`.

## Updates

The app checks the latest release's `VERSION-mac` file (20 s after start, then every 6 hours) and, if
there's a newer version, says so in the menu. It never installs anything by itself. To update:

1. Menu bar icon > **Download version ...**, then quit Talk To Me.
2. Open the download, drag Talk To Me into Applications and choose **Replace**.
3. Open it. If macOS blocks it, click **Open Anyway** in Privacy & Security again.
4. **Switch Accessibility off and on again** (Privacy & Security > Accessibility > Talk To Me). Because the
   app isn't signed by Apple, macOS turns that permission off after every update, even though it may still look
   on. The Setup window opens by itself and points there.

## For developers

- `Sources/TalkToMeCore`: text rules, word list and settings, plain Swift. `TextPipeline.swift` is a line-by-line
  port of talktome.py's text code; `Tests/TalkToMeCoreTests/golden.json` holds talktome.py's own output and the
  tests check the port matches it. After changing text rules in talktome.py, port the change and run
  `python mac/tools/make_golden.py`.
- `Sources/TalkToMe`: the app (menu bar, talk keys, microphone, WhisperKit, paste, pill, setup window).
- `scripts/build.sh` builds `dist/Talk To Me.app` and `dist/TalkToMe-Mac.dmg` (Xcode 16+).
  `.github/workflows/build-mac.yml` runs the tests, builds, and transcribes a `say` recording on a GitHub Mac;
  `release.yml` attaches the .dmg to each release.
- Not signed by Apple on purpose (no paid Developer ID). If that changes, signing and notarization happen
  automatically once these repository secrets exist: `MAC_CERT_P12_BASE64`,
  `MAC_CERT_PASSWORD` (Developer ID Application certificate), `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`.
