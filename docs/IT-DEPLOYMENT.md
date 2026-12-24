# Talk To Me: notes for IT

Talk To Me is a push-to-talk dictation app for Windows. Hold Ctrl+Win, speak, let go, and the words are typed where the cursor is. Speech recognition runs on the computer itself (OpenAI's open Whisper model through the open-source whisper.cpp engine), so audio never leaves the machine.

## What gets installed

`TalkToMe-Setup.exe` is a standard Inno Setup installer. It does not run PowerShell, Python, pip, winget or any script host. Since 2.0 the app is one self-contained program, `TalkToMe.exe` (written in Rust, about 4 MB for the CPU build or 60 MB with the Vulkan graphics code; the installer is about 9 MB), with no other files and no runtime libraries.

| | Per user (default) | All users (`/ALLUSERS`, needs admin) |
|---|---|---|
| Program | `%LOCALAPPDATA%\Programs\TalkToMe` | `C:\Program Files\TalkToMe` |
| Shortcuts | Start menu; optional Startup and Desktop | the same, for all users |
| Uninstall entry | HKCU `...\Uninstall\{8E1B6A52-...}_is1` | HKLM |
| Self-updates | yes, unless turned off by policy | never (IT deploys new versions) |

- Per-user settings, word lists, logs and speech models: `%LOCALAPPDATA%\TalkToMe` (models: 264 MB plus 574 MB on computers with a graphics card; without one, 82 MB on slow computers, or 82 MB plus 264 MB).
- On computers with a graphics driver (`vulkan-1.dll` present) the Vulkan build is installed: recognition runs on a dedicated graphics card (NVIDIA, AMD, Intel Arc) through the normal driver, or on the CPU when there isn't one. Otherwise the CPU build is installed.
- Installing over Talk To Me 1.x (the Python app) replaces it in place: same folder, shortcuts and uninstall entry; its program files (about 1 GB) are removed, and its settings and word lists are carried over.
- No services, drivers, scheduled tasks, browser extensions or firewall rules. No admin rights for the default install.
- Third-party code: whisper.cpp / ggml (MIT), and Rust crates listed in `rust/Cargo.lock`.

Silent install and uninstall:

```
TalkToMe-Setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /TASKS="startup"
"%LOCALAPPDATA%\Programs\TalkToMe\unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES          (keeps the user's data)
"%LOCALAPPDATA%\Programs\TalkToMe\unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES /PURGE   (also deletes %LOCALAPPDATA%\TalkToMe)
```

Add `/ALLUSERS` for a machine-wide install, `/LOG="C:\path\install.log"` for a log, and `/TASKS=""` for no Startup shortcut.

## What it does on the computer

- **Keyboard**: a low-level keyboard hook (`SetWindowsHookEx`, `WH_KEYBOARD_LL`) to notice the hotkey (Ctrl+Win, or the keys the user chose; Ctrl+Alt+Del, Win+L and similar can't be chosen). If the hotkey has a main key, like Ctrl+Space, that key press is kept from other programs. Keystrokes are only compared with the hotkey; they're never stored or sent anywhere.
- **Microphone**: kept open while the app runs so recording starts instantly (Windows shows the mic-in-use icon). Audio is kept in memory only while the hotkey is held and is discarded after it's turned into text.
- **Typing the text**: puts the text on the clipboard, sends Ctrl+V (`SendInput`), then puts the previous clipboard contents back. It can't type into programs running as administrator.
- **Log**: `%LOCALAPPDATA%\TalkToMe\talktome-rs.log` records timings and errors only, capped at about 1 MB. Dictated words are never written to it, and no audio or text is saved anywhere.

## Network use (all HTTPS; nothing else, no telemetry)

| When | Where | What | Can IT control it? |
|---|---|---|---|
| First start | `huggingface.co` and its download CDN | Downloads the model files `ggml-small.en-q8_0.bin` and `ggml-large-v3-turbo-q5_0.bin`, or `ggml-base.en-q8_0.bin` on computers without a graphics card (open Whisper models converted by the whisper.cpp project), from a fixed repository commit; each is checked against a SHA-256 built into the app | `ModelDownloads` = 0 blocks it. Supply models with `ModelSource` or a `models` folder next to the installer. |
| 20 s after start, then every 6 h | `github.com/matmaterablocks/talk-to-me/releases` (redirects to `objects.githubusercontent.com`) | Reads a small `VERSION` file. If newer: downloads `TalkToMe-Update.exe`, checks its SHA-256 against `SHA256SUMS.txt`, and runs it silently when the user isn't dictating | `Updates` = 0 (off) or 1 (manual only); `UpdateSource` points it at an internal web server or file share |

Proxies: downloads go through Windows' own WinHTTP with the system proxy settings (including automatic proxy scripts) and the Windows certificate store.

## Group Policy / registry settings

Copy `packaging/policy/TalkToMe.admx` to `PolicyDefinitions` and `en-US/TalkToMe.adml` to `PolicyDefinitions\en-US`. Settings appear under **Administrative Templates > Talk To Me** (Computer and User). Or set the registry values directly under `HKLM\SOFTWARE\Policies\TalkToMe` (wins) or `HKCU\SOFTWARE\Policies\TalkToMe`. They're read when the app starts.

| Value | Type | Meaning |
|---|---|---|
| `Updates` | DWORD | 0 = never contact the update server; 1 = only when the user clicks Check for updates; 2 = automatic (default) |
| `UpdateSource` | String | `https://...` or a folder / UNC path holding `VERSION`, `SHA256SUMS.txt` and `TalkToMe-Update.exe` copied from a release |
| `ModelDownloads` | DWORD | 0 = never download speech models |
| `ModelSource` | String | Folder / UNC path holding `ggml-small.en-q8_0.bin`, `ggml-large-v3-turbo-q5_0.bin` and `ggml-base.en-q8_0.bin`, e.g. `\\server\share\TalkToMe\models`. Copied to the user's model folder on first use and checked against its SHA-256 |
| `CloudCleanup`, `LogText` | DWORD | From 1.x; nothing to lock in 2.0, which has no cloud feature and never logs words |

## Fully offline install

1. On a computer with internet access, install Talk To Me once and let it start (it downloads its models), or download the models yourself. They end up in `%LOCALAPPDATA%\TalkToMe\models`: `ggml-small.en-q8_0.bin`, `ggml-large-v3-turbo-q5_0.bin` for computers with a graphics card, and `ggml-base.en-q8_0.bin` for slow ones without. They are also at https://huggingface.co/ggerganov/whisper.cpp.
2. Put that `models` folder next to `TalkToMe-Setup.exe` (or on a share named by `ModelSource`).
3. Set `ModelDownloads` = 0 and `Updates` = 0. The installer copies the models in, and the app makes no network connections at all.

## Code signing

Builds are not code-signed yet, so SmartScreen shows "Windows protected your PC" and some security tools rate the files lower. Options: IT signs `TalkToMe-Setup.exe` (and the `TalkToMe.exe` inside) with the company's certificate before deploying it; or the publisher buys a code-signing certificate (an OV certificate, or Microsoft's Azure Trusted Signing service) and the build signs everything automatically. Until then, `SHA256SUMS.txt` on each release gives the expected hashes, and the build is reproducible from the public source by the `Build Windows app` workflow.

## Source and build

- Source: https://github.com/matmaterablocks/talk-to-me (public). Installer recipe: `packaging/installer.iss`; app source: `rust/`.
- Every release is built and tested on a clean GitHub-hosted Windows machine by `.github/workflows/build-rust.yml` (tests, install over the previous Python version, first start with model download, restart, update, uninstall), and the release page lists the SHA-256 of each file.
