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
2. Open it from Applications. Until the app is signed with an Apple Developer ID, macOS says it can't check it:
   click **Done**, then open **System Settings > Privacy & Security**, scroll down to "Talk To Me was blocked" and
   click **Open Anyway**. (Only the first time.)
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

Talk keys can be changed to **Fn / Globe**, **right Option** or **right Command** in the menu.
Voice commands ("new line", "bullet list ... end list", "bold ... end bold", "comma", "open paren" ...)
are listed in the menu under Voice commands.

**Fast** (small English model) is well under a second after you let go on Apple silicon.
**Accurate** (Whisper large-v3 turbo, a one-time 630 MB download when you first pick it) is slower; short
phrases still go through Fast unless you turn on More settings > Full accurate.

Files: settings, `words.txt` and `fixes.txt` are in `~/Library/Application Support/TalkToMe`;
the log is `~/Library/Logs/TalkToMe/talktome.log`.

## Updates

The app checks the latest release's `VERSION-mac` file (20 s after start, then every 6 hours) and, if
there's a newer version, says so in the menu. It never installs anything by itself: you download the new
`.dmg` and drag it over the old app. Without a Developer ID signature, macOS forgets the Accessibility
permission after an update: switch Talk To Me off and on again in Privacy & Security > Accessibility.

## For developers

- `Sources/TalkToMeCore`: text rules, word list and settings, plain Swift. `TextPipeline.swift` is a line-by-line
  port of talktome.py's text code; `Tests/TalkToMeCoreTests/golden.json` holds talktome.py's own output and the
  tests check the port matches it. After changing text rules in talktome.py, port the change and run
  `python mac/tools/make_golden.py`.
- `Sources/TalkToMe`: the app (menu bar, talk keys, microphone, WhisperKit, paste, pill, setup window).
- `scripts/build.sh` builds `dist/Talk To Me.app` and `dist/TalkToMe-Mac.dmg` (Xcode 16+).
  `.github/workflows/build-mac.yml` runs the tests, builds, and transcribes a `say` recording on a GitHub Mac;
  `release.yml` attaches the .dmg to each release.
- Signing and notarization happen automatically once these repository secrets exist: `MAC_CERT_P12_BASE64`,
  `MAC_CERT_PASSWORD` (Developer ID Application certificate), `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`.
