# Talk To Me

Push-to-talk dictation for Windows (and a separate native Mac app in `mac/`). Hold **Ctrl + Win**, speak, release: the text is pasted into whatever text box has focus. Speech recognition runs on your own computer (OpenAI's Whisper through whisper.cpp), so there are no usage limits, no account, and your voice never leaves the machine.

Since 2.0 the Windows app is a single small program written in Rust (`rust/`), replacing the earlier Python app. On a laptop with an NVIDIA T1200, text appears about 0.3 s after you let go of a short phrase and about 1 s after a 10 s take.

## Install

Download [TalkToMe-Setup.exe](https://github.com/matmaterablocks/talk-to-me/releases/latest/download/TalkToMe-Setup.exe) and run it. It's a normal Windows installer of about 9 MB, with no admin rights, no Python and no PowerShell. It installs into `%LOCALAPPDATA%\Programs\TalkToMe` and keeps your settings, word lists and speech models in `%LOCALAPPDATA%\TalkToMe`. You can uninstall it from Settings > Apps. Until the installer is code-signed, Windows may show "Windows protected your PC": click **More info** > **Run anyway**.

- **First start** downloads the speech models once. Fast (`small.en`, 264 MB) comes first, so you can dictate within a minute or so. Accurate (`large-v3-turbo`, 574 MB) follows in the background. Each download is checked against its SHA-256.
- **Graphics card:** with a dedicated graphics card (NVIDIA, AMD or Intel Arc), both models run on it through Vulkan, using the normal graphics driver with no extra libraries. Without one, everything runs on the CPU, because Accurate's big model takes several seconds per take there. On the first start the app times the CPU: quick ones use Fast, and slow ones (older tablets like a Surface Pro 3) use **Light**, a smaller model (`base.en`, 82 MB).
- **Coming from the Python app (1.x):** it updates itself to 2.0, or you can run the installer over it. It installs into the same place, keeps your shortcuts, and brings over your settings, word list and fixes. The Python program files (about 1 GB) are removed by the installer. Its old speech models (about 2 GB) are deleted once the new ones are working. Script installs (`%USERPROFILE%\TalkToMe`) are moved over by their last update.

For company IT (what it touches, network use, Group Policy settings, silent and offline installs), see [docs/IT-DEPLOYMENT.md](docs/IT-DEPLOYMENT.md).

## Updates

About 20 seconds after it starts, and then every 6 hours, Talk To Me checks this repo's latest release. That check is one small file, so dictation is never slowed. When there's a new version, it downloads `TalkToMe-Update.exe` and checks it against the release's `SHA256SUMS.txt`.

- With **Install updates automatically** on (tray > More settings), it installs the update after you haven't dictated for 2 minutes and restarts on the new version.
- With it off (the default for new installs), the tray shows **Install update x.y.z** and you choose when.
- **Check for updates** in the tray checks right away.

IT can turn updates off or point them at an internal server. Copies installed for all users in Program Files never update themselves.

Publishing an update (for the maintainer): change `VERSION` (e.g. 2.0.0 to 2.0.1) and push to main. The Release workflow builds the Windows app and tests installing it (about 15 minutes), builds the Mac app, tags `v2.0.1`, and publishes `TalkToMe-Setup.exe`, `TalkToMe-Update.exe`, `SHA256SUMS.txt`, `TalkToMe.zip` and the Mac dmg, using the commit message as the release notes. The Mac app has its own version in `mac/VERSION`, so Mac users only hear about updates that change the Mac app.

## Use

- **Talk:** hold Ctrl+Win and talk. A small "Listening" pill appears at the bottom of the screen. Release to paste. Say "new line" or "new paragraph" for line breaks. Filler words (um, uh) are removed.
- **Choose your own talk keys:** tray > More settings > **Choose talk keys...**, hold the keys you want, let go, and click Use these keys. The rest of this page says Ctrl+Win; read your own keys instead.
  - Any mix of Ctrl, Win, Alt and Shift works, with or without one other key (Ctrl+Space, Win+H). So does an F-key, Caps Lock, Right Ctrl or Right Alt by itself. Most laptops' Fn key can't be used, because Windows never sees it.
  - Keys that already do something are taken over while Talk To Me runs, and the window tells you what they did when it knows. Quit or pause Talk To Me and they do that again.
  - That works for talk keys with a main key, like Ctrl+Space or F9. Ctrl, Win, Alt and Shift by themselves are always shared with other apps.
  - The major ones are refused: Ctrl+Alt+Del, Win+L, Ctrl+Shift+Esc, Alt+Tab, Alt+F4, anything with Esc, and Ctrl with C, V, X, Z, Y, A or S.
  - If Shift or Alt is one of your talk keys, switch speed or open the scratchpad from the tray instead.
- **Shortcuts still work:** pressing another key while holding (e.g. Ctrl+Win+Left) cancels dictation.
- **Accurate or Fast:** **Ctrl+Win+Shift** flips between them, and the Listening pill shows ⚡ in Fast. In Accurate, phrases under 3 s still go through Fast, because they come out the same and appear sooner. **More settings > Full accurate** uses Accurate for everything.
- **Light or Fast without a graphics card:** the app picks one for the PC it's on. Change it with tray > Speed, or Ctrl+Win+Shift. Light is about 4 times quicker on short takes, and gets one or two more words in a hundred wrong (more with background noise).
- **Hands-free:** double-tap Ctrl+Win, or press Ctrl+Win+Space. It keeps listening with no keys held.
  - To stop and paste, press any key (that key isn't typed), click anywhere, or tap Ctrl+Win again.
  - Esc throws the take away.
  - It stops by itself after 5 minutes, and the pill counts down the last 30 seconds.
- **Long takes:** after 20 s (10 s on a slow CPU) the audio is transcribed in pieces while you keep talking, so only the last piece is left when you stop. The pill also shows the last words heard. Click the pill to open everything heard so far in a scrollable panel. (Slow CPUs skip the live words, so they don't hold up the result.) Turn this off with More settings > Show words as I talk.
- **Scratchpad:** **Ctrl+Win+Alt** (hold) dictates into the scratchpad window instead of the app you're in.
- **Paste back where I started talking** (on by default): if you click into another window while it listens or transcribes, the text still goes to the window you started in. If that window has closed, the text goes to the scratchpad.
- **Voice commands** (tray): "bullet list" ... "end list", "numbered list", "bold" ... "end bold", and "first ... second ... third ..." for automatic numbered lists. Spoken punctuation works too: "semicolon", "open paren" ... "close paren", "question mark", "comma", "period" and more. Lists and bold are pasted as real formatting in Word, Outlook, Gmail and Google Docs, and as Markdown elsewhere.
- **Your word list** (`words.txt`, tray > My words): names and jargon, one per line, given to Whisper as spelling hints. The first 500 characters are used.
- **Auto-fixes** (`fixes.txt`): lines like `Matthew -> Mathew`, applied after each dictation. The easiest way to add one is tray > **Fix a word...**. Both files are re-read when you save them.
- **Paused** (tray) turns the hotkey off until you untick it.

## Settings

Most settings are in the tray menu. The rest are in `%LOCALAPPDATA%\TalkToMe\settings.json` (tray > More settings > Edit settings file). After editing it, open **Talk To Me** from the Start menu or Desktop; if it's already running, that restarts it.

- `mode`: `accurate` (default) or `fast`. `accurate_short_seconds` (3) and `full_accurate` control the short-phrase rule.
- `light` (only without a graphics card): `auto` picks Light or Fast from the CPU's speed, `on` and `off` are your own choice. Set `cpu_fast_seconds` to 0 to have the CPU timed again.
- `release_tail_ms` (200): keeps listening this long after you let go, unless you'd already stopped talking, so a last word isn't cut off. `preroll_ms` (400) keeps audio from just before you press.
- `live_preview` and `live_preview_after_seconds` (20): the words in the pill on long takes.
- `tap_limit_minutes` (5): the longest hands-free take.
- `gpu_device`: -1 picks the dedicated graphics card. Set 0, 1, ... to choose one, including built-in graphics. `use_gpu: false` forces the CPU.
- `fast_model` / `accurate_model` / `light_model`: other ggml models from [whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp) if you want them.
- **Privacy:** nothing you say is stored.
  - Audio stays in memory and is dropped after each take.
  - `talktome-rs.log` only records timings and errors, and is capped at about 1 MB.
  - Dictation goes through the clipboard only to paste. It's marked private, so Windows clipboard history (Win+V) and cloud clipboard sync skip it, and your previous clipboard text is put back.

## Notes

- The mic stays open in the background so recording starts instantly, and Windows shows the mic-in-use icon. Audio is only kept while you talk, plus a short moment before the press and after the release. Before you press, only the last second is held in memory, and it's never saved.
- It can't paste into apps running as administrator.
- Not in 2.0, compared with the Python app:
  - Claude text cleanup
  - Train on my voice and Read aloud (clips you already recorded stay in `%LOCALAPPDATA%\TalkToMe\training`)
  - The shortcut hints panel
  - Single-tap hands-free
  - Choosing a microphone (it uses the Windows default)
  - Typing instead of pasting
- The Python app's source (`talktome.py`) is still in the repo, for reference and for the voice-training scripts.
