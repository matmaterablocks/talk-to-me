# Talk To Me in Rust: port plan

**Why:** one small exe (a few MB plus the model) that starts in about a second, instead of the ~1 GB
Python bundle. A single native binary is also much easier to code-sign and to get past IT review.

**Status 12/8:** the Rust app ships as Windows 2.0.0 and replaces the Python app (see item 9). Before that
the rule was: the Python app stays the shipping version until the Rust app reaches parity. Speed comes first: anything that could slow listening or
transcription gets measured against the Python app and flagged before it ships. The Mac app stays native
Swift + WhisperKit (`mac/`).

## Engine

| Python today | Rust |
|---|---|
| faster-whisper (CTranslate2), int8_float16 on CUDA | whisper.cpp via `whisper-rs`, `cuda` feature for NVIDIA, CPU otherwise |
| Fast = small.en, Accurate = large-v3-turbo | ggml `small.en` and `large-v3-turbo` (q5_0 / q8_0 quantized) |
| sounddevice, stream kept open | `cpal` (WASAPI), stream kept open, 1 s ring buffer for pre-roll |
| `keyboard` hook | `windows-sys` `WH_KEYBOARD_LL` hook (modifiers only) |
| clipboard + Ctrl+V via ctypes | same Win32 calls via `windows-sys` |
| tkinter pill, hint panel, scratchpad, Fix dialog, read-aloud | TBD: `winit` + `tiny-skia` for the pill; small native dialogs (or `egui`) for the rest |
| pystray tray | `tray-icon` + `muda` menus |
| updater.py + Inno Setup | GitHub releases + signed single-exe updater (checksum check kept) |

**Benchmark, 12/7 on GDH9YD3 (T1200 4 GB, Xeon W-11855M), TTS clips, median of 5 warm runs, seconds:**

| Clip | Python turbo (GPU) | Rust turbo q5_0 (CUDA) | Python small.en (GPU) | Rust small.en (CUDA) | Rust small.en (CPU) |
|---|---|---|---|---|---|
| 2.7 s | 3.09 | **0.67** | 0.74 | **0.36** | 0.89 |
| 5.7 s | 3.14 | **1.32** | 0.82 | **0.79** | 1.06 |
| 17.8 s | 3.33 | **2.96** | **1.10** | 1.86 | - |
| model load + warm-up | 2.82 | **1.58** | 0.85 | 1.04 | 1.38 |

(Python CPU small.en measured 1.3-1.85 s on 11/30.) q8_0 turbo ≈ q5_0. What it took: encoder window sized to the take
(`trim_encoder`, same rule as Python's chunk_length; the full 30 s window costs ~4.3 s turbo / ~2 s small),
no temperature fallback, whisper.cpp built with clang-cl (MSVC's build was ~10x slower on CPU). Still slower: long
takes in Fast with the f16 small.en model.

**12/8 update: quantized small.en (q8_0) fixes Fast.** Same clips, CUDA, trimmed: f16 0.34 / 0.76 / 1.81 s,
**q8_0 0.15 / 0.24 / 0.93 s**, q5_1 0.16 / 0.24 / 0.91 s (q5_1 changed one word, so q8_0 is the default). Python
small.en: 0.74 / 0.82 / 1.10. Turbo q8_0 ≈ q5_0 (0.71 s on 5.7 s), so Accurate stays q5_0.

**12/8 real takes on the laptop (letting go to text on screen):** short (Fast) 0.3-0.4 s vs Python Fast 0.9-1.0 s;
4-6 s (Accurate) 0.8-1.0 s; 8 s 1.2 s; 15 s 1.45 s vs Python Accurate ~3 s. The key was keeping the GPU awake with
tiny passes on the *take's own* model state (Fast, or Accurate once the hold passes the adaptive cutoff) and through
the release tail: a laptop GPU idles at ~300 MHz, and a separate warm-up state only won back part of the loss.

**12/8 Vulkan retest: fastest backend on the T1200.** The first Vulkan build ran on the laptop's Intel UHD
(Vulkan device 0) instead of the NVIDIA card; that was the "slow and repeated words" result. On the T1200
(device 1), trimmed, same clips 2.7 / 5.7 / 17.8 s:

| Model | Vulkan | CUDA | Python (CTranslate2, CUDA) |
|---|---|---|---|
| small.en q8_0 (Fast) | **0.09 / 0.13 / 0.35 s** | 0.15 / 0.24 / 0.93 s | 0.74 / 0.82 / 1.10 s |
| large-v3-turbo q5_0 (Accurate) | **0.25 / 0.28 / 0.62 s** | 0.67 / 1.32 / 2.96 s | 3.09 / 3.14 / 3.33 s |

Same text as CUDA. After 3 s idle the GPU clocks down (small.en 5.7 s: 0.41 s; turbo 0.44 s); keep-awake pulses on
the take's own state bring it back to 0.13 / 0.28 s. Vulkan needs no extra DLLs (no 0.5 GB cuBLAS) and runs on any
GPU, so it may replace the CUDA build. `gpu_device` now defaults to -1 = the dedicated card.

Exe sizes: CPU 1.7 MB, CUDA 49 MB + cudart (cuBLAS ~0.5 GB still needed, as today), Vulkan 57 MB (no extra DLLs).

## In this first PR (core loop)

- Ctrl+Win push-to-talk (Start menu suppressed on release)
- Mic always open, 400 ms pre-roll, 200 ms release tail
- whisper.cpp transcription, greedy, no previous-text conditioning, model warmed up at start
- Paste into the window where talking started (refocus if needed), clipboard restored after
- Fast / Accurate: both models loaded at start, Ctrl+Win+Shift switches (that take isn't dictated, mode is saved),
  adaptive Accurate (takes under 3 s go through Fast), `full_accurate` setting; Whisper's "Thank you." junk dropped
- Pill (Loading / Listening ● or ⚡ / Transcribing, coral, bottom-centre of the screen you're on, never takes focus)
  and tray icon (Accurate / Fast / Full accurate / Open settings file / Quit); app icon + version info embedded in the exe
- Settings in `%APPDATA%\TalkToMe-rs\config.json` (separate from the Python app's)
- CI: Windows build + tests, CPU-only exe as a workflow artifact

## Still to port, in order

1. ~~Fast / Accurate~~ (done; first start on Fast while Accurate downloads comes with the installer)
2. ~~Pill + tray~~ (done; still to add: Fast bolt badge on the tray icon, light/dark taskbar icon)
3. ~~Hands-free~~ (done: double-tap or Ctrl+Win+Space; any key (kept from the app), a lone modifier tap, a click or
   the talk keys stop it; Esc cancels; shortcuts keep listening; 5-min limit with a 30 s countdown; text goes back to
   the window and text box you started in, then you're returned to where you were. Tap-to-toggle not ported:
   off by default in Python and unused)
4. ~~Paste guard + scratchpad~~ (done: "Paste back where I started talking" toggle; scratchpad window (Ctrl+Win+Alt,
   tray, or when the start window has closed; Copy all / Clear / On top); missed key-ups cleared like 1.0.8's fix)
5. ~~Text pipeline~~ (done: rust/src/text.rs is a line-by-line port of talktome.py's local cleanup, fix_numbers,
   spoken punctuation, voice formatting and Markdown-to-HTML; `cargo test` checks it against the same 135 cases
   as the Mac app's golden.json (135/135). Clipboard gets plain text + HTML. Tray > Voice commands toggles them.)
6. ~~Personal lists~~ (done: words.txt as Whisper's hint, fixes.txt applied after cleanup, both re-read when
   edited; Fix a word dialog (select a word in the last dictation, type the fix, optionally add to the word list);
   Tray > My words; Tray > Paused.)
7. ~~Long takes~~ (done: once 20 s are waiting, the audio up to the next pause (forced at 27 s) is transcribed
   while you keep talking, with the earlier parts as context, so only the last part is left at release.
   Live preview: past 20 s (`live_preview_after_seconds`), the pill shows the last words heard, from a Fast pass
   about once a second; tray > More settings toggles it. A pass in flight at release can add ~0.1-0.3 s, long
   takes only.)
8. ~~Privacy defaults~~ (done by design: the Rust app stores no audio and no text. talktome-rs.log has timings,
   start-up and error lines only, capped at ~1 MB. Dictations go on the clipboard marked private (kept out of
   clipboard history and cloud sync), and your previous clipboard text is put back. Voice training stays in
   the Python app.)
9. ~~Updates + installer~~ (done for 2.0.0: packaging/installer.iss installs over the Python app (same AppId, folder,
   TalkToMe.exe and shortcuts) and removes its program files; Vulkan exe when the PC has vulkan-1.dll, else CPU.
   Settings in %LOCALAPPDATA%\TalkToMe\settings.json; the Python config.json (packaged or script install) is
   carried over on first start (rust/src/migrate.rs). Models fetched on first start (rust/src/models.rs: pinned
   Hugging Face commit, SHA-256 checked, WinHTTP so the system proxy works), Fast first; old CTranslate2 models
   removed once the new ones load. Self-update (rust/src/update.rs) and IT policies (rust/src/policy.rs) as in
   Python. Script installs get packaging/handover/talktome.py in TalkToMe.zip, which runs the new installer.
   build-rust.yml tests install over Python 1.1.1, first start, restart, update, uninstall. Not done: code signing.)
10. **Light, for PCs without a graphics card** (after 2.0.3): base.en q8_0 instead of small.en. The first start on such
   a PC times a short take (`cpu_fast_seconds`) and uses Light when Fast would need over 1.5 s; tray > Speed or
   Ctrl+Win+Shift switches (saved as `light` on/off). Slow CPUs also get
   long takes cut into pieces from 10 s on instead of 20, and no live preview.
   Two cores of an EPYC 7763, 5 s / 18 s takes: small.en q8_0 1.70 / 4.1 s, base.en q8_0 0.48 / 1.15 s (0.38 s with
   an 8 s window), base.en q5_1 0.63 / 1.4 s, tiny.en q8_0 0.23 / 0.55 s. Word errors on 96 LibriSpeech clips, clean /
   noisy (12 dB): small 4.2 / 5.6%, base 5.7 / 9%, tiny 8.5 / 13% (tiny also made things up on short takes).
11. **Not ported** (Python-only features dropped in 2.0 unless asked for): optional Claude cleanup, Train on my
    voice / Read aloud, shortcut hints panel, tap to toggle, choosing a microphone, type mode.
12. ~~Custom talk keys~~ (done: tray > More settings > Choose talk keys...; rules in rust/src/keys.rs, window in
    keypick.rs. A main key is swallowed in the hook, which is what makes it win over other programs' shortcuts.)

## Stays in Python for now

- **Voice training / fine-tune** (`dev/ttm-train`, train.py, evaluate.py) and the read-aloud recorder.
  The Rust app will save training clips in the same format, and a fine-tuned model is converted to
  ggml with whisper.cpp's `convert-h5-to-ggml.py` so the Rust app can load "My voice" Fast.
- Model download helper (until the Rust installer fetches models itself).

## Building

```
cd rust
cargo build --release                 # CPU
cargo build --release --features cuda # NVIDIA (needs CUDA toolkit + cmake + LLVM)
```
The app downloads its models itself into `%LOCALAPPDATA%\TalkToMe\models\`; by hand they're (from https://huggingface.co/ggerganov/whisper.cpp):
`ggml-small.en-q8_0.bin` (Fast, required; q8_0 is 2x faster than f16 on the T1200, same text) and `ggml-large-v3-turbo-q5_0.bin` (Accurate, optional),
or set `fast_model` / `accurate_model` in settings.json. A `config.json` next to TalkToMe.exe makes a portable copy
(settings, lists, log there; never self-updates).
Debug builds keep a console window showing load time and per-take timings.
