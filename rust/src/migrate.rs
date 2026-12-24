//! First start after moving over from the Python app: bring its settings along.
//!
//! The installed Python app kept config.json, words.txt and fixes.txt in %LOCALAPPDATA%\TalkToMe (the folder
//! this app uses too, so the lists are simply already there). The older script install kept them next to
//! talktome.py in %USERPROFILE%\TalkToMe; those are copied over (the old folder is left as it was).
//! Only settings this app has are read; anything it doesn't know is ignored.

use crate::config::{self, Config};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Where a Python install's config.json may be, newest kind first.
fn python_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![config::app_dir()];
    if let Some(home) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(home).join("TalkToMe"));
    }
    dirs
}

/// Runs once, before the settings file exists. Writes settings.json (from the Python settings when found).
pub fn run() {
    let Some(dir) = python_dirs().into_iter().find(|d| d.join("config.json").is_file()) else {
        return;
    };
    let old = match std::fs::read_to_string(dir.join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
    {
        Some(v) => v,
        None => {
            crate::log::note(&format!("couldn't read the Python app's settings in {}", dir.display()));
            return;
        }
    };
    let mut cfg = Config::default();
    apply(&mut cfg, &old);
    config::save(&cfg);
    let here = config::app_dir();
    if dir != here {
        for name in ["words.txt", "fixes.txt"] {
            if dir.join(name).is_file() && !here.join(name).is_file() {
                let _ = std::fs::copy(dir.join(name), here.join(name));
            }
        }
    }
    crate::log::note(&format!("brought settings over from the Python app in {}", dir.display()));
}

/// The Python settings that mean the same thing here.
fn apply(cfg: &mut Config, old: &Value) {
    let b = |k: &str| old.get(k).and_then(Value::as_bool);
    let f = |k: &str| old.get(k).and_then(Value::as_f64);
    // Speed: small.en (or any small/base/tiny model) was Fast; large-v3-turbo and the rest were Accurate.
    if let Some(model) = old.get("model").and_then(Value::as_str) {
        let fast = ["small", "base", "tiny"].iter().any(|m| model.starts_with(m));
        cfg.mode = if fast { "fast" } else { "accurate" }.into();
    }
    if let Some(v) = b("full_accurate") {
        cfg.full_accurate = v;
    }
    if let Some(v) = f("accurate_short_seconds") {
        cfg.accurate_short_seconds = v as f32;
    }
    if let Some(v) = old.get("language").and_then(Value::as_str) {
        cfg.language = v.into();
    }
    if let Some(v) = f("preroll_ms") {
        cfg.preroll_ms = v as u32;
    }
    if let Some(v) = f("release_tail_ms") {
        cfg.release_tail_ms = v as u32;
    }
    if let Some(v) = f("max_hint_chars") {
        cfg.max_hint_chars = v as usize;
    }
    if let Some(v) = f("tap_limit_minutes") {
        cfg.tap_limit_minutes = v as f32;
    }
    for (key, field) in [
        ("double_tap_handsfree", &mut cfg.double_tap_handsfree),
        ("paste_only_same_window", &mut cfg.paste_only_same_window),
        ("remove_fillers", &mut cfg.remove_fillers),
        ("fix_numbers", &mut cfg.fix_numbers),
        ("voice_punctuation", &mut cfg.voice_punctuation),
        ("voice_formatting", &mut cfg.voice_formatting),
        ("auto_numbered_lists", &mut cfg.auto_numbered_lists),
        ("rich_paste", &mut cfg.rich_paste),
        ("add_trailing_space", &mut cfg.add_trailing_space),
    ] {
        if let Some(v) = b(key) {
            *field = v;
        }
    }
    // ["ctrl", "windows"]; keys that can't be used here leave the default.
    if let Some(keys) = old.get("hotkey").and_then(Value::as_array) {
        let names: Vec<&str> = keys.iter().filter_map(Value::as_str).collect();
        if let Ok(k) = crate::keys::TalkKeys::parse(&names.join("+")) {
            cfg.talk_keys = k.stored();
        }
    }
    // Installs from before 1.0.10 had no auto_update key and installed updates by themselves.
    cfg.auto_update = b("auto_update").unwrap_or(true);
    if let Some(v) = old.get("update_repo").and_then(Value::as_str) {
        if !v.is_empty() {
            cfg.update_repo = v.into();
        }
    }
    // Live preview is left at this app's default (only past 20 s): the Python one showed words on every take.
}

/// The Python app's speech models (CTranslate2 folders, 0.1-1.6 GB each) once this app's own are in place.
/// Only the stock models it downloaded; anything else in the folder (a voice-trained model) is left alone.
pub fn remove_python_models(models: &Path) {
    let mut freed = 0u64;
    for name in ["large-v3-turbo", "small.en", "base.en", "tiny.en", "medium.en", "large-v3", "distil-large-v3"] {
        let model = models.join(name);
        for dir in [model.clone(), models.join(format!("{name}.downloading")), models.join(format!("{name}.copying"))] {
            // A stock model folder, or one left half-downloaded / half-copied.
            if dir.is_dir() && (dir != model || dir.join("model.bin").is_file()) {
                freed += dir_size(&dir);
                if std::fs::remove_dir_all(&dir).is_err() {
                    crate::log::note(&format!("couldn't remove the old model folder {}", dir.display()));
                }
            }
        }
    }
    if freed > 0 {
        crate::log::note(&format!("removed the Python app's speech models ({} MB)", freed / 1_000_000));
    }
}

fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() => dir_size(&e.path()),
                    _ => e.metadata().map(|m| m.len()).unwrap_or(0),
                })
                .sum()
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_settings_carry_over() {
        let old: Value = serde_json::from_str(
            r#"{"model": "small.en", "full_accurate": true, "voice_punctuation": false, "release_tail_ms": 150,
                "tap_limit_minutes": 3, "hotkey": ["ctrl", "windows"], "unknown": 1}"#,
        )
        .unwrap();
        let mut cfg = Config::default();
        apply(&mut cfg, &old);
        assert_eq!(cfg.mode, "fast");
        assert!(cfg.full_accurate);
        assert!(!cfg.voice_punctuation);
        assert_eq!(cfg.release_tail_ms, 150);
        assert_eq!(cfg.tap_limit_minutes, 3.0);
        assert!(cfg.auto_update, "an install from before the auto_update setting kept updating by itself");

        let mut cfg = Config::default();
        apply(&mut cfg, &serde_json::from_str(r#"{"model": "large-v3-turbo", "auto_update": false}"#).unwrap());
        assert_eq!(cfg.mode, "accurate");
        assert!(!cfg.auto_update);
        assert_eq!(cfg.talk_keys, "ctrl+win");

        apply(&mut cfg, &serde_json::from_str(r#"{"hotkey": ["right ctrl"]}"#).unwrap());
        assert_eq!(cfg.talk_keys, "right ctrl");
    }
}
