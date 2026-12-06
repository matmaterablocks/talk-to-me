# Talk To Me: notes for IT

Talk To Me is a push-to-talk dictation app for Windows. Hold Ctrl+Win, speak, let go, and the words are typed where the cursor is. Speech recognition runs on the computer itself (OpenAI's open Whisper model through the open-source faster-whisper engine), so audio never leaves the machine.

## What gets installed

`TalkToMe-Setup.exe` is a standard Inno Setup installer. It does not run PowerShell, Python, pip, winget or any script host; the app is a single packaged program (`TalkToMe.exe`, built with PyInstaller) with its libraries next to it.

| | Per user (default) | All users (`/ALLUSERS`, needs admin) |
|---|---|---|
| Program | `%LOCALAPPDATA%\Programs\TalkToMe` | `C:\Program Files\TalkToMe` |
| Shortcuts | Start menu; optional Startup and Desktop | the same, for all users |
| Uninstall entry | HKCU `...\Uninstall\{8E1B6A52-...}_is1` | HKLM |
| Self-updates | yes, unless turned off by policy | never (IT deploys new versions) |

- Per-user settings, word lists, logs and speech models: `%LOCALAPPDATA%\TalkToMe` (models are 0.3 to 1.6 GB each).
- On computers with an NVIDIA driver (`nvcuda.dll` present), NVIDIA's cuBLAS and cuDNN libraries go into a `cuda` subfolder so recognition runs on the GPU. Otherwise the app runs on the CPU with smaller models.
- No services, drivers, scheduled tasks, browser extensions or firewall rules. No admin rights for the default install.
- `components.txt` in the program folder lists every third-party package and version in that build.

Silent install and uninstall:

```
TalkToMe-Setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /TASKS="startup"
"%LOCALAPPDATA%\Programs\TalkToMe\unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES          (keeps the user's data)
"%LOCALAPPDATA%\Programs\TalkToMe\unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES /PURGE   (also deletes %LOCALAPPDATA%\TalkToMe)
```

Add `/ALLUSERS` for a machine-wide install, `/LOG="C:\path\install.log"` for a log, and `/TASKS=""` for no Startup shortcut.

## What it does on the computer

- **Keyboard**: a low-level keyboard hook (`SetWindowsHookEx`, `WH_KEYBOARD_LL`) to notice the Ctrl+Win hotkey. Keystrokes are only compared with the hotkey; they're never stored or sent anywhere.
- **Microphone**: kept open while the app runs so recording starts instantly (Windows shows the mic-in-use icon). Audio is kept in memory only while the hotkey is held and is discarded after it's turned into text.
- **Typing the text**: puts the text on the clipboard, sends Ctrl+V (`SendInput`), then puts the previous clipboard contents back. It can't type into programs running as administrator.
- **Log**: `%LOCALAPPDATA%\TalkToMe\talktome.log` records timings and errors, capped at about 3 MB (1 MB file + 2 rotated copies). Dictated words are not written to the log unless the user turns `log_dictated_text` on (the `LogText` policy prevents that).
- **Optional, off by default**: "Train on my voice" saves voice clips and their text in `%LOCALAPPDATA%\TalkToMe\training`, on this computer only, when the user turns it on.

## Network use (all HTTPS; nothing else, no telemetry)

| When | Where | What | Can IT control it? |
|---|---|---|---|
| First use of each speech model | `huggingface.co` and its download CDN | Downloads the model files (open models published by Systran) | `ModelDownloads` = 0 blocks it. Supply models with `ModelSource` or a `models` folder next to the installer. |
| 20 s after start, then every 6 h | `github.com/matmaterablocks/talk-to-me/releases` (redirects to `objects.githubusercontent.com`) | Reads a small `VERSION` file. If newer: downloads `TalkToMe-Update.exe`, checks its SHA-256 against `SHA256SUMS.txt`, and runs it silently when the user isn't dictating | `Updates` = 0 (off) or 1 (manual only); `UpdateSource` points it at an internal web server or file share |
| Only if the user turns on "Claude cleanup" and enters their own API key | `api.anthropic.com` | The transcribed text (never audio), to fix punctuation | `CloudCleanup` = 0 blocks it |

Proxies: downloads use the Windows proxy settings.

## Group Policy / registry settings

Copy `packaging/policy/TalkToMe.admx` to `PolicyDefinitions` and `en-US/TalkToMe.adml` to `PolicyDefinitions\en-US`. Settings appear under **Administrative Templates > Talk To Me** (Computer and User). Or set the registry values directly under `HKLM\SOFTWARE\Policies\TalkToMe` (wins) or `HKCU\SOFTWARE\Policies\TalkToMe`. They're read when the app starts.

| Value | Type | Meaning |
|---|---|---|
| `Updates` | DWORD | 0 = never contact the update server; 1 = only when the user clicks Check for updates; 2 = automatic (default) |
| `UpdateSource` | String | `https://...` or a folder / UNC path holding `VERSION`, `SHA256SUMS.txt` and `TalkToMe-Update.exe` copied from a release |
| `ModelDownloads` | DWORD | 0 = never download speech models |
| `ModelSource` | String | Folder / UNC path with one folder per model, e.g. `\\server\share\TalkToMe\models\large-v3-turbo\model.bin`. Copied to the user's model folder on first use |
| `CloudCleanup` | DWORD | 0 = the optional Claude cleanup can't be turned on |
| `LogText` | DWORD | 0 = dictated words never go into the log |

## Fully offline install

1. On a computer with internet access, install Talk To Me once and let it start (it downloads its models), or download the models yourself. They end up in `%LOCALAPPDATA%\TalkToMe\models` (`large-v3-turbo`, `small.en`, `tiny.en` for NVIDIA computers; `small.en`, `base.en` for others).
2. Put that `models` folder next to `TalkToMe-Setup.exe` (or on a share named by `ModelSource`).
3. Set `ModelDownloads` = 0 and `Updates` = 0. The installer copies the models in, and the app makes no network connections at all.

## Code signing

Builds are not code-signed yet, so SmartScreen shows "Windows protected your PC" and some security tools rate the files lower. Options: IT signs `TalkToMe-Setup.exe` (and the `TalkToMe.exe` inside) with the company's certificate before deploying it; or the publisher buys a code-signing certificate (an OV certificate, or Microsoft's Azure Trusted Signing service) and the build signs everything automatically. Until then, `SHA256SUMS.txt` on each release gives the expected hashes, and the build is reproducible from the public source by the `Build Windows installer` workflow.

## Source and build

- Source: https://github.com/matmaterablocks/talk-to-me (public). Installer recipe: `packaging/installer.iss`; app recipe: `packaging/talktome.spec`.
- Every release is built and tested on a clean GitHub-hosted Windows machine by `.github/workflows/build-windows.yml` (install, update, uninstall, and a transcription test), and the release page lists the SHA-256 of each file.
