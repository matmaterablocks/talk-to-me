//! Settings, read from `%LOCALAPPDATA%\TalkToMe\settings.json` (created on first run: from the Python app's
//! config.json in the same folder when there is one, see migrate.rs, else with defaults).
//! The Python app used config.json there with other keys, so the Rust app has its own file name.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// whisper.cpp ggml models. Fast is always loaded; Accurate is loaded too when its file exists,
    /// so adding Shift to the talk keys switches instantly.
    pub fast_model: PathBuf,
    pub accurate_model: PathBuf,
    /// The small model Light uses, on PCs without a graphics card.
    pub light_model: PathBuf,
    /// Light, only on PCs without a graphics card: "auto" (used when Fast would be slow on this CPU), "on", "off".
    /// Picking Fast or Light in the tray, or Shift + the talk keys, sets on/off.
    pub light: String,
    /// What "auto" goes by: seconds a short take needs with Fast on this CPU, measured once. 0 = measure at next start.
    pub cpu_fast_seconds: f32,
    /// "accurate" or "fast". Saved when you switch with Shift + the talk keys.
    pub mode: String,
    /// In Accurate, takes shorter than this go through Fast (same words on a short phrase, ~1 s sooner).
    pub accurate_short_seconds: f32,
    /// Use Accurate even for short phrases.
    pub full_accurate: bool,
    /// Spoken language ("en"), or "auto".
    pub language: String,
    /// Audio kept from just before the hotkey went down, so first words aren't clipped.
    pub preroll_ms: u32,
    /// Keep recording this long after release, so last words aren't clipped.
    pub release_tail_ms: u32,
    /// CPU threads for whisper.cpp. 0 = automatic: physical cores (what the Python app found fastest).
    pub threads: u32,
    /// Use the GPU when the build has CUDA or Vulkan.
    pub use_gpu: bool,
    /// Size the encoder to the take instead of a fixed 30 s window (much faster on short takes;
    /// the Python app does the same with chunk_length). Turn off if short takes come out wrong.
    pub trim_encoder: bool,
    /// While you hold the keys, run tiny passes so a laptop GPU is at full speed when you let go.
    pub keep_gpu_awake: bool,
    /// Pause between keep-awake passes while the keys are held (lower = GPU stays clocked higher).
    pub keep_awake_gap_ms: u64,
    /// Restart the whole app quietly every this many hours, once you've stepped away (no take for 15 min, no
    /// keyboard or mouse for 10). 0 = never.
    pub auto_restart_hours: f32,
    /// Seconds counter in the Listening pill while you talk (testing aid, off by default).
    pub show_timer: bool,
    /// The keys to hold while you talk: "ctrl+win", "right ctrl", "ctrl+space", "f9"... Easiest to change with
    /// tray > More settings > Choose talk keys, which says what can't be used (keys.rs has the rules).
    pub talk_keys: String,
    /// Double-tap the talk keys (or add Space to them) for hands-free: listens until any key or click,
    /// then pastes where you started. Esc throws the take away.
    pub double_tap_handsfree: bool,
    /// A hands-free take stops by itself after this long and is transcribed (the pill counts down the last 30 s).
    pub tap_limit_minutes: f32,
    /// The text goes into the window you started talking in, even if you've clicked into another one since:
    /// it switches back, pastes, and returns you. If that window has closed, the text goes to the scratchpad.
    pub paste_only_same_window: bool,
    /// Text rules (same as the Python app): drop um/uh, 9.30 -> 9:30 and spoken O -> 0 in numbers,
    /// say "comma" / "period" / "open paren", say "bullet list" / "numbered list" / "bold ... end bold",
    /// first/second/third makes a numbered list, lists and bold also go on the clipboard as HTML.
    pub remove_fillers: bool,
    pub fix_numbers: bool,
    pub voice_punctuation: bool,
    pub voice_formatting: bool,
    pub auto_numbered_lists: bool,
    pub rich_paste: bool,
    /// A space after each dictation, so the next one doesn't run into it.
    pub add_trailing_space: bool,
    /// Long takes: once you've talked this long, the pill shows the last words heard (a quick Fast pass about
    /// once a second), so you can see it's working. Can add ~0.1-0.3 s after you let go, on long takes only.
    pub live_preview: bool,
    pub live_preview_after_seconds: f32,
    /// How much of words.txt goes to Whisper as hints.
    pub max_hint_chars: usize,
    /// Which GPU to use when there are several: -1 = the dedicated graphics card if there is one, 0 = first, 1 = second...
    pub gpu_device: i32,
    /// whisper.cpp flash attention on the GPU (usually faster).
    pub flash_attn: bool,
    /// Words that help Whisper spell names (same idea as words.txt in the Python app).
    pub initial_prompt: String,
    /// Install updates by themselves once the app is idle. Off: the app still checks, then asks in the tray.
    /// New installs start with it off; people moving over from the Python app keep their choice.
    pub auto_update: bool,
    /// Where updates come from: a GitHub repo ("owner/name"). The UpdateSource policy overrides it.
    pub update_repo: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            fast_model: app_dir().join("models").join("ggml-small.en-q8_0.bin"),
            accurate_model: app_dir().join("models").join("ggml-large-v3-turbo-q5_0.bin"),
            light_model: app_dir().join("models").join("ggml-base.en-q8_0.bin"),
            light: "auto".into(),
            cpu_fast_seconds: 0.0,
            mode: "accurate".into(),
            accurate_short_seconds: 3.0,
            full_accurate: false,
            language: "en".into(),
            preroll_ms: 400,
            release_tail_ms: 200,
            threads: 0,
            use_gpu: true,
            flash_attn: true,
            gpu_device: -1,
            keep_gpu_awake: true,
            keep_awake_gap_ms: 20,
            auto_restart_hours: 3.0,
            show_timer: false,
            talk_keys: crate::keys::TalkKeys::DEFAULT.stored(),
            double_tap_handsfree: true,
            tap_limit_minutes: 5.0,
            paste_only_same_window: true,
            remove_fillers: true,
            fix_numbers: true,
            voice_punctuation: true,
            voice_formatting: true,
            auto_numbered_lists: true,
            rich_paste: true,
            add_trailing_space: true,
            max_hint_chars: 500,
            live_preview: true,
            live_preview_after_seconds: 20.0,
            trim_encoder: true,
            initial_prompt: String::new(),
            auto_update: false,
            update_repo: "matmaterablocks/talk-to-me".into(),
        }
    }
}

/// The folder with settings, word lists, log and speech models: next to TalkToMe.exe when a config.json is
/// there (a portable copy you can try without installing), otherwise %LOCALAPPDATA%\TalkToMe, the same
/// folder the Python app used, so word lists, fixes and voice-training clips stay where they were.
pub fn app_dir() -> PathBuf {
    if let Some(dir) = portable_dir() {
        return dir;
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("TalkToMe")
}

fn portable_dir() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join("config.json").is_file().then_some(dir)
}

/// settings.json, or config.json in a portable copy.
pub fn path() -> PathBuf {
    match portable_dir() {
        Some(dir) => dir.join("config.json"),
        None => app_dir().join("settings.json"),
    }
}

pub fn models_dir() -> PathBuf {
    app_dir().join("models")
}

/// True the first time the app runs for this user (no settings file yet).
pub fn is_new() -> bool {
    !path().is_file()
}

pub fn load() -> Config {
    match std::fs::read_to_string(path()) {
        Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|e| {
            crate::log::note(&format!("{} unreadable ({e}); using defaults", path().display()));
            Config::default()
        }),
        Err(_) => {
            let cfg = Config::default();
            save(&cfg);
            cfg
        }
    }
}

/// The talk keys from the settings, or Ctrl + Win when they can't be used (a typo in the file, say).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn talk_keys(cfg: &Config) -> crate::keys::TalkKeys {
    crate::keys::TalkKeys::parse(&cfg.talk_keys).unwrap_or_else(|why| {
        crate::log::note(&format!("talk_keys in the settings: {why} Using Ctrl + Win."));
        crate::keys::TalkKeys::DEFAULT
    })
}

pub fn save(cfg: &Config) {
    let _ = std::fs::create_dir_all(app_dir());
    let _ = std::fs::write(path(), serde_json::to_string_pretty(cfg).unwrap());
}
