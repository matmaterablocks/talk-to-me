//! Talk To Me (Rust). Hold Ctrl+Win, speak, release: the words are pasted where you were typing.
//!
//! Core loop only, see docs/RUST-PORT.md for what's still to port.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod bench;
mod config;
mod stt;

#[cfg(windows)]
mod hotkey;
#[cfg(windows)]
mod paste;
#[cfg(windows)]
mod ui;

/// Which model a take goes through: Fast, or Accurate except for short phrases (unless Full accurate).
fn pick_accurate(cfg: &config::Config, have_accurate: bool, samples: usize) -> bool {
    have_accurate
        && cfg.mode == "accurate"
        && (cfg.full_accurate || samples as f32 >= cfg.accurate_short_seconds * audio::WHISPER_RATE as f32)
}

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--bench") {
        std::process::exit(bench::run(&args[1..]));
    }

    let (tx, rx) = std::sync::mpsc::channel();
    // Models load here while the tray icon and pill come up on the main thread.
    std::thread::spawn(move || {
        let mut cfg = config::load();
        ui::show("Loading speech model...", ui::AMBER);
        let load = |cfg: &config::Config, path: &std::path::Path| {
            let t = Instant::now();
            let r = stt::Transcriber::load(cfg, path);
            match &r {
                Ok(_) => eprintln!("loaded {} in {:.2} s", path.display(), t.elapsed().as_secs_f32()),
                Err(e) => eprintln!("{e}"),
            }
            r.ok()
        };
        let Some(mut fast) = load(&cfg, &cfg.fast_model) else {
            ui::show("Talk To Me: speech model missing (see settings file)", ui::AMBER);
            std::thread::sleep(Duration::from_secs(8));
            std::process::exit(1)
        };
        // Accurate is optional: without its file, everything goes through Fast.
        let mut accurate = if cfg.accurate_model.exists() { load(&cfg, &cfg.accurate_model) } else { None };
        let mic = match audio::Recorder::open(cfg.preroll_ms) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{e}");
                ui::show("Talk To Me: no microphone found", ui::AMBER);
                std::thread::sleep(Duration::from_secs(8));
                std::process::exit(1)
            }
        };
        ui::hide();

        let has_accurate = accurate.is_some();
        let fast_now = move |cfg: &config::Config| cfg.mode == "fast" || !has_accurate;
        // Tray checkmarks + hover text follow the current mode.
        let publish = move |cfg: &config::Config| {
            let fast = fast_now(cfg);
            *ui::STATUS.lock().unwrap() = ui::Status { fast, full_accurate: cfg.full_accurate, has_accurate };
            ui::set_tray_tip(if fast { "Talk To Me \u{2014} Fast" } else { "Talk To Me \u{2014} Accurate" });
        };
        publish(&cfg);
        let mut target = 0usize;
        let mut cancelled = false;
        let switch = |cfg: &mut config::Config, fast: bool| {
            cfg.mode = if fast { "fast".into() } else { "accurate".into() };
            config::save(cfg);
            publish(cfg);
            let label = if fast_now(cfg) { "\u{26A1}  Fast" } else { "\u{25CF}  Accurate" };
            ui::flash(label, ui::CORAL, 1200);
        };
        for ev in rx {
            match ev {
                hotkey::Event::Start { target: hwnd } => {
                    target = hwnd;
                    cancelled = false;
                    mic.start();
                    ui::show(if fast_now(&cfg) { "\u{26A1}  Listening" } else { "\u{25CF}  Listening" }, ui::CORAL);
                }
                hotkey::Event::Toggle => {
                    cancelled = true;
                    let to_fast = cfg.mode != "fast";
                    switch(&mut cfg, to_fast);
                }
                hotkey::Event::SetFast(fast) => switch(&mut cfg, fast),
                hotkey::Event::ToggleFullAccurate => {
                    cfg.full_accurate = !cfg.full_accurate;
                    config::save(&cfg);
                    publish(&cfg);
                }
                hotkey::Event::Stop => {
                    if cancelled {
                        mic.stop();
                        continue;
                    }
                    std::thread::sleep(Duration::from_millis(cfg.release_tail_ms as u64));
                    let audio = mic.stop();
                    if audio.len() < audio::WHISPER_RATE as usize / 4 {
                        ui::hide(); // accidental tap
                        continue;
                    }
                    ui::show("\u{25CF}  Transcribing", ui::BLUE);
                    let t = Instant::now();
                    let use_accurate = pick_accurate(&cfg, has_accurate, audio.len());
                    let engine = match (use_accurate, accurate.as_mut()) {
                        (true, Some(a)) => a,
                        _ => &mut fast,
                    };
                    let result = engine.transcribe(&audio);
                    ui::hide();
                    match result {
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
