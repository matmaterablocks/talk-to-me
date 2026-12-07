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

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};

    let cfg = config::load();
    let t = Instant::now();
    let mut stt = match stt::Transcriber::load(&cfg) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    eprintln!("model ready in {:.2} s: {}", t.elapsed().as_secs_f32(), cfg.model.display());
    let mic = audio::Recorder::open(cfg.preroll_ms).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut target = 0usize;
        for ev in rx {
            match ev {
                hotkey::Event::Start { target: hwnd } => {
                    target = hwnd;
                    mic.start();
                }
                hotkey::Event::Stop => {
                    std::thread::sleep(Duration::from_millis(cfg.release_tail_ms as u64));
                    let audio = mic.stop();
                    if audio.len() < audio::WHISPER_RATE as usize / 4 {
                        continue; // accidental tap
                    }
                    let t = Instant::now();
                    match stt.transcribe(&audio) {
                        Ok(text) => {
                            eprintln!(
                                "{:.1} s audio -> {:.2} s",
                                audio.len() as f32 / audio::WHISPER_RATE as f32,
                                t.elapsed().as_secs_f32()
                            );
                            paste::paste_into(target as _, &text);
                        }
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
