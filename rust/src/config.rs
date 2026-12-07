//! Settings, read from `%APPDATA%\TalkToMe-rs\config.json` (created with defaults on first run).
//! Kept separate from the Python app's config so the two never fight while both exist.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Path to a whisper.cpp ggml model, e.g. ggml-small.en.bin (Fast) or ggml-large-v3-turbo-q5_0.bin (Accurate).
    pub model: PathBuf,
    /// Spoken language ("en"), or "auto".
    pub language: String,
    /// Audio kept from just before the hotkey went down, so first words aren't clipped.
    pub preroll_ms: u32,
    /// Keep recording this long after release, so last words aren't clipped.
    pub release_tail_ms: u32,
    /// CPU threads for whisper.cpp. 0 = physical cores (what the Python app found fastest).
    pub threads: u32,
    /// Use the GPU when the build has CUDA.
    pub use_gpu: bool,
    /// Words that help Whisper spell names (same idea as words.txt in the Python app).
    pub initial_prompt: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model: app_dir().join("models").join("ggml-small.en.bin"),
            language: "en".into(),
            preroll_ms: 400,
            release_tail_ms: 200,
            threads: 0,
            use_gpu: true,
            initial_prompt: String::new(),
        }
    }
}

pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("TalkToMe-rs")
}

pub fn load() -> Config {
    let path = app_dir().join("config.json");
    match std::fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            eprintln!("config.json unreadable ({e}); using defaults");
            Config::default()
        }),
        Err(_) => {
            let cfg = Config::default();
            let _ = std::fs::create_dir_all(app_dir());
            let _ = std::fs::write(&path, serde_json::to_string_pretty(&cfg).unwrap());
            cfg
        }
    }
}
