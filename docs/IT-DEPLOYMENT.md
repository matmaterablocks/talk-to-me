# Talk To Me: notes for IT

Talk To Me is a push-to-talk dictation app for Windows. Hold Ctrl+Win, speak, let go, and the words are typed where the cursor is. Speech recognition runs on the computer itself (OpenAI's open Whisper model through the open-source faster-whisper engine), so audio never leaves the machine.

## Which installer

| File | Size | Contains | Downloads on first start |
|---|---|---|---|
| `TalkToMe-Setup.exe` | about 80 MB | the app | NVIDIA GPU libraries (about 1.25 GB, NVIDIA computers only) and speech models (0.1 to 1.6 GB each), unless supplied locally or blocked by policy |
| `TalkToMe-Setup-Full.exe` | about 970 MB | the app and NVIDIA's GPU libraries | speech models only, unless supplied locally or blocked by policy |

**Recommended for a managed rollout:** stage everything once with `TalkToMe.exe --prepare-offline <folder>` (see [Fully offline install](#fully-offline-install)), set the `Downloads` policy to 0, and deploy either installer with the staged folders next to it. The app then makes no network connections apart from updates, which you can also turn off or point at an internal share.

### How first-start downloads are kept safe

The small installer is small because the big, rarely changing pieces (NVIDIA's GPU libraries and the speech models) are fetched by the app the first time they're needed. That means the app downloads files at run time, so it does it as strictly as possible:

- **Allow list built into the app.** `components.json` (inside the program folder, `_internal\components.json`; source: `packaging/components.json`) lists every file the app may download: the URL, the exact version, the size and the SHA-256. Nothing else is ever downloaded, and a model that isn't on the list is refused.
- **Pinned versions.** GPU libraries: NVIDIA's official `nvidia-cublas-cu12` 12.9.2.10 and `nvidia-cudnn-cu12` 9.28.1.4 packages from PyPI (`files.pythonhosted.org`). Speech models: one fixed commit of each model repository on `huggingface.co`. A change upstream can't change what the app gets; only a new, reviewed release can.
- **Verified before use.** HTTPS only (a redirect to plain HTTP is refused), Windows' certificate store and proxy settings. Every file is checked against its SHA-256 and size; a mismatch is deleted and never used. Files are written under a temporary name and only moved into place once complete.
- **Nothing downloaded is executed as a program.** The GPU libraries are NVIDIA's DLLs, loaded by the app; the models are data files.
- **Same bytes either way.** The build fetches the GPU libraries for `TalkToMe-Setup-Full.exe` with the same code and the same pins, so the full installer and a first-start download produce identical files.
- **Can be turned off.** `Downloads` = 0 blocks all of it; `GpuSource` and `ModelSource` supply the files from a share (also hash-checked when the app copies them).

Trade-off in plain words: the small installer is quicker to download and to scan, but the first start needs the internet (or a staged folder). The full installer, or a staged folder plus `Downloads` = 0, means the app never fetches anything at run time.

## What gets installed

Both are standard Inno Setup installers. It does not run PowerShell, Python, pip, winget or any script host; the app is a single packaged program (`TalkToMe.exe`, built with PyInstaller) with its libraries next to it.

| | Per user (default) | All users (`/ALLUSERS`, needs admin) |
|---|---|---|
| Program | `%LOCALAPPDATA%\Programs\TalkToMe` | `C:\Program Files\TalkToMe` |
| Shortcuts | Start menu; optional Startup and Desktop | the same, for all users |
| Uninstall entry | HKCU `...\Uninstall\{8E1B6A52-...}_is1` | HKLM |
| Self-updates | yes, unless turned off by policy | never (IT deploys new versions) |

- Per-user settings, word lists, logs and speech models: `%LOCALAPPDATA%\TalkToMe` (models are 0.3 to 1.6 GB each).
- On computers with an NVIDIA driver (`nvcuda.dll` present), NVIDIA's cuBLAS and cuDNN libraries go into a `cuda` subfolder of the program folder so recognition runs on the GPU (from the full installer, from a staged `cuda` folder next to the installer, or downloaded on first start; an all-users install that can't write to Program Files keeps a downloaded copy in `%LOCALAPPDATA%\TalkToMe\cuda`). Without them the app runs on the CPU with smaller models.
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
- **Log**: `%LOCALAPPDATA%\TalkToMe\talktome.log` records timings and errors. The installed app does not write dictated words to the log unless the user turns `log_dictated_text` on (the `LogText` policy prevents that).
- **Optional, off by default**: "Train on my voice" saves voice clips and their text in `%LOCALAPPDATA%\TalkToMe\training`, on this computer only, when the user turns it on.

## Network use (all HTTPS; nothing else, no telemetry)

| When | Where | What | Can IT control it? |
|---|---|---|---|
| First use of each speech model | `huggingface.co` and its download CDN | Downloads the pinned model files (open models published by Systran and Mobius Labs), each SHA-256 checked | `Downloads` = 0 blocks it. Supply models with `ModelSource` or a `models` folder next to the installer. |
| First start on an NVIDIA computer without the GPU libraries (small installer only) | `files.pythonhosted.org` | Downloads NVIDIA's pinned cuBLAS and cuDNN packages (about 1.25 GB), checks their SHA-256, keeps only the DLLs, restarts the app | `Downloads` = 0 blocks it. Use `TalkToMe-Setup-Full.exe`, a `cuda` folder next to the installer, or `GpuSource`. |
| 20 s after start, then every 6 h | `github.com/matmaterablocks/talk-to-me/releases` (redirects to `objects.githubusercontent.com`) | Reads a small `VERSION` file. If newer: downloads `TalkToMe-Update.exe`, checks its SHA-256 against `SHA256SUMS.txt`, and runs it silently when the user isn't dictating | `Updates` = 0 (off) or 1 (manual only); `UpdateSource` points it at an internal web server or file share |
| Only if the user turns on "Claude cleanup" and enters their own API key | `api.anthropic.com` | The transcribed text (never audio), to fix punctuation | `CloudCleanup` = 0 blocks it |

Proxies: downloads use the Windows proxy settings.

## Group Policy / registry settings

Copy `packaging/policy/TalkToMe.admx` to `PolicyDefinitions` and `en-US/TalkToMe.adml` to `PolicyDefinitions\en-US`. Settings appear under **Administrative Templates > Talk To Me** (Computer and User). Or set the registry values directly under `HKLM\SOFTWARE\Policies\TalkToMe` (wins) or `HKCU\SOFTWARE\Policies\TalkToMe`. They're read when the app starts.

| Value | Type | Meaning |
|---|---|---|
| `Updates` | DWORD | 0 = never contact the update server; 1 = only when the user clicks Check for updates; 2 = automatic (default) |
| `UpdateSource` | String | `https://...` or a folder / UNC path holding `VERSION`, `SHA256SUMS.txt` and `TalkToMe-Update.exe` copied from a release |
| `Downloads` | DWORD | 0 = never download speech models or GPU libraries (the older `ModelDownloads` = 0 does the same) |
| `ModelSource` | String | Folder / UNC path with one folder per model, e.g. `\\server\share\TalkToMe\models\large-v3-turbo\model.bin`. Copied to the user's model folder on first use and checked against the pinned SHA-256 |
| `GpuSource` | String | Folder / UNC path with the NVIDIA DLLs (the `cuda` folder from `--prepare-offline`). Copied in on first start and checked against the pinned SHA-256 |
| `CloudCleanup` | DWORD | 0 = the optional Claude cleanup can't be turned on |
| `LogText` | DWORD | 0 = dictated words never go into the log |

## Fully offline install

1. On one computer with internet access, install Talk To Me (either installer) and run:
   ```
   "%LOCALAPPDATA%\Programs\TalkToMe\TalkToMe.exe" --prepare-offline D:\TalkToMe-offline
   ```
   It downloads the pinned GPU libraries and all approved models (about 3.6 GB), verifies every file's SHA-256, and writes `D:\TalkToMe-offline\cuda`, `D:\TalkToMe-offline\models\<name>` and a `prepare-offline.log`. It exits with code 0 on success. Options: `--no-gpu`, `--no-models`, `--models large-v3-turbo,small.en,tiny.en` (NVIDIA computers use `large-v3-turbo`, `small.en`, `tiny.en`; others `small.en`, `base.en`).
2. Put the `cuda` and `models` folders next to `TalkToMe-Setup.exe` (the installer copies them in), or put them on a share and set `GpuSource` and `ModelSource`.
3. Set `Downloads` = 0 and `Updates` = 0 (or `UpdateSource` to an internal share). The app then makes no network connections at all.

## Code signing

Builds are not code-signed yet, so SmartScreen shows "Windows protected your PC" and some security tools rate the files lower. Options: IT signs `TalkToMe-Setup.exe` (and the `TalkToMe.exe` inside) with the company's certificate before deploying it; or the publisher buys a code-signing certificate (an OV certificate, or Microsoft's Azure Trusted Signing service) and the build signs everything automatically. Until then, `SHA256SUMS.txt` on each release gives the expected hashes, and the build is reproducible from the public source by the `Build Windows installer` workflow.

## Source and build

- Source: https://github.com/matmaterablocks/talk-to-me (public). Installer recipe: `packaging/installer.iss`; app recipe: `packaging/talktome.spec`.
- Every release is built and tested on a clean GitHub-hosted Windows machine by `.github/workflows/build-windows.yml` (install, update, uninstall, and a transcription test), and the release page lists the SHA-256 of each file.
