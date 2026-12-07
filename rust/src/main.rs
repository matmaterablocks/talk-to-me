//! Talk To Me (Rust). Hold Ctrl+Win, speak, release: the words are pasted where you were typing.
//!
//! Core loop only, see docs/RUST-PORT.md for what's still to port.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod stt;

#[cfg(windows)]
mod hotkey;
#[cfg(windows)]
mod paste;

/// Which model a take goes through: Fast, or Accurate except for short phrases (unless Full accurate).
fn pick_accurate(cfg: &config::Config, have_accurate: bool, samples: usize) -> bool {
    have_accurate
        && cfg.mode == "accurate"
        && (cfg.full_accurate || samples as f32 >= cfg.accurate_short_seconds * audio::WHISPER_RATE as f32)
}

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};

    let mut cfg = config::load();
    let load = |path: &std::path::Path| {
        let t = Instant::now();
        let r = stt::Transcriber::load(&cfg, path);
        match &r {
            Ok(_) => eprintln!("loaded {} in {:.2} s", path.display(), t.elapsed().as_secs_f32()),
            Err(e) => eprintln!("{e}"),
        }
        r.ok()
    };
    let Some(mut fast) = load(&cfg.fast_model) else { std::process::exit(1) };
    // Accurate is optional: without its file, everything goes through Fast.
    let mut accurate = if cfg.accurate_model.exists() { load(&cfg.accurate_model) } else { None };
    let mic = audio::Recorder::open(cfg.preroll_ms).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut target = 0usize;
        let mut cancelled = false;
        for ev in rx {
            match ev {
                hotkey::Event::Start { target: hwnd } => {
                    target = hwnd;
                    cancelled = false;
                    mic.start();
                }
                hotkey::Event::Toggle => {
                    cancelled = true;
                    cfg.mode = if cfg.mode == "accurate" { "fast".into() } else { "accurate".into() };
                    config::save(&cfg);
                    eprintln!("mode: {}", cfg.mode);
                }
                hotkey::Event::Stop => {
                    if cancelled {
                        mic.stop();
                        continue;
                    }
                    std::thread::sleep(Duration::from_millis(cfg.release_tail_ms as u64));
                    let audio = mic.stop();
                    if audio.len() < audio::WHISPER_RATE as usize / 4 {
                        continue; // accidental tap
                    }
                    let t = Instant::now();
                    let use_accurate = pick_accurate(&cfg, accurate.is_some(), audio.len());
                    let engine = match (use_accurate, accurate.as_mut()) {
                        (true, Some(a)) => a,
                        _ => &mut fast,
                    };
                    match engine.transcribe(&audio) {
                        Ok(text) if !stt::is_junk(&text, audio.len()) => {
                            eprintln!(
                                "{:.1} s audio -> {:.2} s ({})",
                                audio.len() as f32 / audio::WHISPER_RATE as f32,
                                t.elapsed().as_secs_f32(),
                                if use_accurate { "accurate" } else { "fast" }
                            );
                            paste::paste_into(target as _, &text);
                        }
                        Ok(_) => {}
                        Err(e) => eprintln!("transcribe failed: {e}"),
                    }
                }
            }
        }
    });
    hotkey::run(tx);
}

#[cfg(not(windows))]
fn main() {
    // Mac stays native Swift (mac/). This crate is Windows-first.
    eprintln!("Talk To Me (Rust) currently runs on Windows only.");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_takes_go_fast_in_accurate() {
        let mut cfg = config::Config::default();
        let s = audio::WHISPER_RATE as usize;
        assert!(!pick_accurate(&cfg, true, 2 * s));
        assert!(pick_accurate(&cfg, true, 4 * s));
        assert!(!pick_accurate(&cfg, false, 4 * s));
        cfg.full_accurate = true;
        assert!(pick_accurate(&cfg, true, s));
        cfg.mode = "fast".into();
        assert!(!pick_accurate(&cfg, true, 10 * s));
    }
}
