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

1. Download [TalkToMe-Mac.dmg](https://github.com/matmaterablocks/talk-to-me/releases/latest/download/TalkToMe-Mac.dmg) and drag Talk To Me into Applications.
2. First open: System Settings > Privacy & Security > **Open Anyway**.
3. Allow the Microphone and Accessibility. Hold **Control + Option** and talk.

After an update, switch Accessibility off and on for Talk To Me.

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

**Accurate** (the default: Whisper large-v3 turbo, a one-time 630 MB download on first start) is slower but
makes fewer mistakes on longer takes; short phrases still go through Fast unless you turn on More settings >
Full accurate, and everything uses Fast until the download is done.
**Fast** (small English model) is well under a second after you let go on Apple silicon.

Long takes: after 20 s the pill shows the last words it has heard (a rough preview; click the pill for a panel
with everything so far, click again to close; it never takes focus or stops a hands-free take). Long takes are
also turned into text in pieces while you talk, at pauses, so only the last part is left when you let go. The
preview is only shown, never saved or logged; turn it off in More settings > Show words as I talk.

Files: settings, `words.txt` and `fixes.txt` are in `~/Library/Application Support/TalkToMe`;
the log is `~/Library/Logs/TalkToMe/talktome.log`.

## Updates

The menu says when there's a new version (it never installs anything by itself). Quit Talk To Me, drag the
new one into Applications, open it, then switch Accessibility off and on for Talk To Me.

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
