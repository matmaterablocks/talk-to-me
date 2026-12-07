# Talk To Me

Push-to-talk dictation for Windows. Hold **Ctrl + Win**, speak, release: the text is pasted into whatever text box has focus. Speech recognition runs locally on your GPU (faster-whisper, `large-v3-turbo`), so there are no usage limits and no internet needed.

## Install

**Installer (recommended):** download [TalkToMe-Setup.exe](https://github.com/matmaterablocks/talk-to-me/releases/latest/download/TalkToMe-Setup.exe) and run it. It's a normal Windows installer: no admin rights, no Python, no PowerShell. It installs into `%LOCALAPPDATA%\Programs\TalkToMe`, keeps your settings, word lists and speech models in `%LOCALAPPDATA%\TalkToMe`, and appears in Settings > Apps for uninstalling. The first start downloads the speech models (up to 2 GB, once). If you used the older script install, your settings, lists and training clips are copied over on first start, and the speech models it already downloaded are reused. Until the installer is code-signed, Windows may show "Windows protected your PC": click **More info** > **Run anyway**.

For company IT (what it touches, network use, Group Policy settings, silent and offline installs): see [docs/IT-DEPLOYMENT.md](docs/IT-DEPLOYMENT.md).

**Script install (for development):**

1. Download [TalkToMe.zip](https://github.com/matmaterablocks/talk-to-me/releases/latest/download/TalkToMe.zip), right-click it and choose **Extract All** (running it from inside the zip won't work).
2. Open the extracted folder and double-click **Install Talk To Me**. If Windows shows a blue "Windows protected your PC" box, click **More info** > **Run anyway**.
3. Wait for "All done". The first install downloads about 1 to 3 GB and takes a few minutes.

What it does, with no admin rights needed:

- Installs into `%USERPROFILE%\TalkToMe` with its own Python environment. If Python 3.12 isn't installed, it offers to install it for your account (via winget), or opens the download page.
- With an NVIDIA graphics card it runs on the GPU (`large-v3-turbo` for Accurate, `small.en` for Fast). Without one it runs on the CPU with smaller models (`small.en` for Accurate, `base.en` for Fast) so it stays quick, and skips the 1 GB of GPU libraries.
- Adds Startup, Start menu and Desktop shortcuts and launches the app. A red mic icon appears in the system tray.
- Updates install themselves (see below). Running the installer again also updates and keeps your config.json. If something fails, the window says why and the details are in `%USERPROFILE%\TalkToMe\install.log`.
- If the window says running scripts is disabled, your company blocks PowerShell scripts by policy; IT has to allow it.
- **Uninstall Talk To Me** removes the app, its shortcuts and settings.

Windows only. Most co-workers are on Macs, which would need a separate version.

## Updates

Talk To Me updates itself from this GitHub repo. About 20 seconds after it starts, and then every 6 hours, it checks the latest release (one small download, so dictation is never slowed).

- Found at start-up: it waits until you're not dictating, shows "Updating Talk To Me...", and restarts on the new version.
- Found later in the day: you get a Windows notification and a **Restart to update** item in the tray. Otherwise it installs the next time Talk To Me starts (e.g. at sign-in).
- Tray: **Check for updates** checks right away and installs if there's something new. **Install updates automatically** turns the background checks off.
- Your config.json and logs are kept. The replaced files are kept in `%USERPROFILE%\TalkToMe\previous-version`, and if an update fails, the old version is put back automatically (details in talktome.log).

The installed app (TalkToMe-Setup.exe) updates the same way, but by downloading `TalkToMe-Update.exe`, checking its SHA-256 and running it silently. IT can turn updates off or point them at an internal server (see docs/IT-DEPLOYMENT.md).

Publishing an update (for the maintainer): change `VERSION` (e.g. 1.0.0 to 1.0.1) and push to main. The Release workflow builds and tests the Windows installers (about 30 to 60 minutes), tags `v1.0.1`, and publishes TalkToMe-Setup.exe, TalkToMe-Update.exe, SHA256SUMS.txt and TalkToMe.zip, using the commit message as the release notes. Pushes that don't touch VERSION don't reach anyone.

## Use

- Hold Ctrl+Win and talk. A small "Listening" pill appears at the bottom of the screen. Release to paste.
- Say "new line" or "new paragraph" for line breaks. Filler words (um, uh) are removed.
- Pressing another key while holding (e.g. Ctrl+Win+Left) cancels dictation, so normal Windows shortcuts still work.
- **Ctrl+Win+Shift** flips between Accurate and Fast (a "Fast mode" / "Accurate mode" notice pops up). In Fast mode the Listening pill shows ⚡ and the tray mic gets a lightning bolt badge.
- **Ctrl+Win+Alt** (hold) dictates into the scratchpad window instead of the focused app. Each dictation is also copied to the clipboard; the window has Copy all and Clear.
- **Voice formatting** (tray toggle): say "bullet list" to start a list and "end list" (or "bullet list" again) to finish. Whisper often hears "end list" as "and list" or "in list"; those close an open list too.
  - For exact items, say "bullet" (or "next item", or "new line") before each one. Then commas and periods inside an item are kept. Saying "bullet" before two or more items starts a list by itself.
  - Without those words, items split on sentences, and a sentence of short pieces ("eggs, milk and bread") splits on the commas. "First ... second ..." inside a list also separates items.
  - "numbered list" makes 1. 2. 3. With **Auto lists** on (tray), saying "first ... second ... third ..." (three or more, in order) makes a numbered list without any command.
  - Say "bold", pause, the words, then "end bold" (Whisper often hears it as "and bold" or "in bold", which also work). A take that starts with "Bold." with no ending is bolded to the end.
- **Spoken punctuation** (tray toggle, on): "semicolon", "colon", "open paren" ... "close paren", "open quote" ... "close quote", "open bracket" ... "close bracket", "dash" (em dash), "hyphen" ("well hyphen known"), "question mark", "exclamation point", "dot dot dot", "comma", "period". The comma or period Whisper adds when you pause around a command is dropped. A mark you talk about stays as words ("a comma", "the period", "a period of time", "a dash of salt"). Takes well under a millisecond.
  - Formatted text is pasted as Markdown (`- item`, `**bold**`) for plain text boxes, plus HTML so Word, Outlook, Gmail and Google Docs show real bullets and bold. Turn off `rich_paste` in config.json for Markdown only.
- **Shortcut hints**: while you hold Ctrl+Win, a panel in the bottom-right corner lists the other key shortcuts (after 0.25 s, so quick Windows shortcuts don't flash it). To add a row, edit `SHORTCUTS` / `VOICE_HINTS` in talktome.py. Turn off from the tray or with `shortcut_hints` in config.json.
- **Live preview** (off by default, tray toggle): the Listening pill shows your words about once a second while you talk, using the Fast model. It shows only the last few words so it stays readable. The final text is still the full pass. If you let go while a preview pass is running, the paste can come about 0.3 s later.
- **Your word list** (`words.txt`, tray: My words > Edit word list): names and jargon, one per line. They're given to Whisper as spelling hints. Only the first 500 characters are used (`max_hint_chars`), so put the most important words first. Tested: the list size made no measurable difference to speed.
- **Auto-fixes** (`fixes.txt`): lines like `Matthew -> Mathew`. After each dictation, those words are swapped (whole words, any capitals, `Matthew's` too). Takes well under a millisecond. Easiest way to add one: tray > **Fix a word...**, select the wrong word in your last dictation, type what it should be, Save. It can also add the right word to your word list.
  - Both files are re-read when you save them (no restart) and are kept through updates and reinstalls.
- **Train on my voice** (tray): collects your own voice clips so Whisper can later be fine-tuned on how you talk. Everything stays in the `training` folder next to the app and never leaves your computer.
  - **Read aloud (a few minutes a day)...**: a guided session. The first time, it explains what to do. Hold the hotkey, read the sentence shown, let go: the clip is saved with that sentence as its text, and you see what Whisper heard. Nothing is typed while the window is open. There are 14 sets (emails, chat messages, meeting notes, numbers and dates, voice commands, stories and more, plus sentences built from your word list), about 25 minutes in all. A session is 5 minutes (`training_minutes_per_day`) with progress bars for today and overall. Close the window any time: every clip is already saved and the next session picks up where you stopped. Redo and Skip buttons for misreads.
  - **Daily reminder** (on): once a day, shortly after start, the pill suggests a session if today's isn't done. Only after you've started, and never once you've reached the goal.
  - **Save my dictations for training** (off by default): saves each dictation's audio and final text (after auto-fixes, and Fix a word updates it). It's written after the paste, so it adds no wait. Clips under 1 s or over 30 s are skipped.
  - Aim for 30 to 60 minutes in total; the menu shows how much you have.
- Tray menu, kept short so it isn't overwhelming:
  - Speed (Fast or Accurate), Paused
  - Voice commands (the things you can say, plus the Voice formatting, Spoken punctuation and Auto lists switches), Fix a word, My words, Scratchpad
  - Train on my voice (shows here once you've started; until then it's under More settings)
  - More settings: Catch clipped words, Shortcut hints, Live preview, Install updates automatically, Edit settings file, Open log
  - Check for updates, Quit

## Settings

Edit `%USERPROFILE%\TalkToMe\config.json`, then open **Talk To Me** from the Desktop or Start menu. If it's already running, that restarts it with the new settings.

- `hotkey`: e.g. `["ctrl", "windows"]`, `["ctrl", "alt"]`, `["right ctrl"]`
- `model`: `large-v3-turbo` (Accurate, the default for new installs: about 1.5 s after you let go on longer takes, a few fewer mistakes) or `small.en` (Fast, about 0.5 s). Easiest to switch from the tray's Speed menu. Computers without an NVIDIA GPU use `small.en` for Accurate and `base.en` for Fast.
- `vocabulary`: starter words used to create `words.txt` the first time (edit `words.txt` after that)
- `output_mode`: `paste` (default) or `type` (for apps that block paste)
- `release_tail_ms` (default 200): keeps listening this long after you let go, so a last word you're still finishing isn't cut off. The paste comes about 0.15 s later than with it off (measured: Fast went from about 0.45 s to 0.60 s after release); 0 turns it off. Also in the tray under **Catch clipped words**.
- **Accurate** sends short phrases (under `accurate_short_seconds`, default 3 s of audio) through the Fast model, so a quick "hello" pastes in ~0.5 s instead of ~1.5 s. Longer takes use the Accurate model. To always use Accurate, tick **More settings > Full accurate** (`full_accurate`). Ctrl+Win+Shift still just flips Fast / Accurate.
- **Hands-free: double-tap Ctrl+Win, or press Ctrl+Win+Space** (`double_tap_handsfree`, on by default; More settings > Double-tap Ctrl+Win for hands-free). Same starts as Wispr Flow. It keeps listening with no keys held. To stop and paste: press any key (that key isn't typed; a lone Win tap doesn't open the Start menu), click the mouse anywhere, or tap Ctrl+Win again. Esc throws the take away. Shortcuts like Alt+Tab or Ctrl+C don't stop it. It stops by itself after `tap_limit_minutes` (5). Normal holds never wait for it: the first tap must be shorter than `min_hold_seconds` (0.25 s), and those taps were always thrown away.
- **Single tap for hands-free** (More settings, `tap_to_toggle`, off by default): one quick tap of Ctrl+Win (under `tap_max_seconds`, 0.35 s) starts hands-free; it stops the same way.
- **Paste back where I started talking** (`paste_only_same_window`, on by default): if you click into another window while it listens or transcribes, it switches back to the window you started in, pastes there, and returns you to where you were. Only if that window has closed do the words go to the scratchpad (and the clipboard).
- **Privacy**: by default nothing you say is stored. Audio stays in memory and is dropped after each take, and `talktome.log` only gets timings and errors (`log_dictated_text`, off by default, adds your words). Dictation goes through the clipboard only to paste, is marked private so Windows clipboard history (Win+V) and cloud clipboard sync skip it, and your previous clipboard text is put back. Words are only saved if you turn on **Save my dictations for training** or use **Read aloud**, and only leave the computer if you set up Claude cleanup with an API key (off by default).
- `release_tail_smart` (default on): skips the rest of that wait when the audio at the moment you let go is as quiet as your pauses, i.e. you'd already finished talking. It decides 80 ms after the release, so the paste comes about 0.12 s sooner on those takes (about half of them in testing). Checked on 41 saved takes: no ending was lost. The key click on release doesn't count as talking. Tray: Catch clipped words > Skip it when you'd already stopped talking.
- `preroll_ms` (default 400): keeps this much audio from just before you press the hotkey, so an early first syllable isn't lost. No added wait. Same tray menu.
- `llm_cleanup` + `anthropic_api_key`: optional Claude pass that fixes mis-heard words, punctuation and false starts. Off by default; adds about a second. `llm_model` defaults to `claude-opus-5-5` at `low` effort; `claude-haiku-5-5` is faster and cheaper.

## Measured on this laptop (NVIDIA T1200), time from letting go to text

| Take | Before | Accurate now | Fast now |
|---|---|---|---|
| 4 s phrase | 1.9 s | 1.5 s | 0.4 s |
| 9 s prompt | 1.8 s | 1.5 s | 0.5 s |
| 39 s ramble | 3.8 s | 1.5 s | 0.4 s |

Each pass costs about 1.5 s on this GPU no matter how short the clip, so long takes are transcribed in pieces while you're still talking, and a tiny model keeps the GPU awake during the hold.

## Notes

- The mic stays open in the background so recording starts instantly. Windows shows the mic-in-use icon; audio is only kept while the keys are held, plus a short moment before the press and after the release (see `preroll_ms` and `release_tail_ms`). Before you press, only the last second is held in memory and it's never saved.
- It can't paste into apps running as administrator unless it's also run as administrator.
