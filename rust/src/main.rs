//! Talk To Me (Rust). Hold Ctrl+Win, speak, release: the words are pasted where you were typing.
//!
//! Core loop only, see docs/RUST-PORT.md for what's still to port.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod bench;
mod config;
mod log;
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

        // Keeps the GPU clocked up while you hold the keys: the worker itself runs tiny passes on the
        // model the take will most likely use, between events (see stt::Transcriber::pulse).
        let keep_awake = cfg.use_gpu && cfg.keep_gpu_awake && stt::GPU_BUILD;
        let gap = Duration::from_millis(cfg.keep_awake_gap_ms);
        let mut held_since: Option<Instant> = None;
        let mut shown_secs = 0u64;

        let has_accurate = accurate.is_some();
        let fast_now = move |cfg: &config::Config| cfg.mode == "fast" || !has_accurate;
        // Tray checkmarks + hover text follow the current mode.
        let publish = move |cfg: &config::Config| {
            let fast = fast_now(cfg);
            *ui::STATUS.lock().unwrap() = ui::Status { fast, full_accurate: cfg.full_accurate, has_accurate };
            ui::set_tray_tip(if fast { "Talk To Me \u{2014} Fast" } else { "Talk To Me \u{2014} Accurate" });
        };
        publish(&cfg);
        // "Listening", plus whole seconds held when the timer is on.
        let listening_label = move |cfg: &config::Config, secs: Option<u64>| {
            let icon = if fast_now(cfg) { "\u{26A1}" } else { "\u{25CF}" };
            match secs {
                Some(s) => format!("{icon}  Listening  {s} s"),
                None => format!("{icon}  Listening"),
            }
        };
        let mut target = 0usize;
        let mut cancelled = false;
        let switch = |cfg: &mut config::Config, fast: bool| {
            cfg.mode = if fast { "fast".into() } else { "accurate".into() };
            config::save(cfg);
            publish(cfg);
            let label = if fast_now(cfg) { "\u{26A1}  Fast" } else { "\u{25CF}  Accurate" };
            ui::flash(label, ui::CORAL, 1200);
        };
        loop {
            let ev = match held_since {
                Some(since) if keep_awake || cfg.show_timer => match rx
                    .recv_timeout(if keep_awake { gap } else { Duration::from_millis(100) })
                {
                    Ok(ev) => ev,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let secs = since.elapsed().as_secs();
                        if cfg.show_timer && secs != shown_secs {
                            shown_secs = secs;
                            ui::show(&listening_label(&cfg, Some(secs)), ui::CORAL);
                        }
                        if keep_awake {
                            let samples = (since.elapsed().as_secs_f32() * audio::WHISPER_RATE as f32) as usize;
                            match (pick_accurate(&cfg, has_accurate, samples), accurate.as_mut()) {
                                (true, Some(a)) => a.pulse(),
                                _ => fast.pulse(),
                            }
                        }
                        continue;
                    }
                    Err(_) => break,
                },
                _ => match rx.recv() {
                    Ok(ev) => ev,
                    Err(_) => break,
                },
            };
            match ev {
                hotkey::Event::Start { target: hwnd } => {
                    target = hwnd;
                    cancelled = false;
                    mic.start();
                    held_since = Some(Instant::now());
                    shown_secs = 0;
                    ui::show(&listening_label(&cfg, cfg.show_timer.then_some(0)), ui::CORAL);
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
                    let released = Instant::now();
                    let since = held_since.take();
                    if cancelled {
                        mic.stop();
                        continue;
                    }
                    // Release tail: keep recording a moment in case the last word was still going, unless
                    // the mic shows you'd already stopped (decided 80 ms after key-up, like the Python app).
                    // The GPU stays busy through the tail too, so its clocks haven't dropped when the take starts.
                    let held = since.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);
                    let likely_accurate =
                        pick_accurate(&cfg, has_accurate, (held * audio::WHISPER_RATE as f32) as usize);
                    let mut wait = |until: Instant| {
                        while Instant::now() < until {
                            if keep_awake {
                                match (likely_accurate, accurate.as_mut()) {
                                    (true, Some(a)) => a.pulse(),
                                    _ => fast.pulse(),
                                }
                            } else {
                                std::thread::sleep(until - Instant::now());
                            }
                        }
                    };
                    let tail = cfg.release_tail_ms as u64;
                    let probe = tail.min(80);
                    wait(released + Duration::from_millis(probe));
                    let skipped_tail = mic.quiet_now();
                    if !skipped_tail {
                        wait(released + Duration::from_millis(tail));
                    }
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
                            let stt_s = t.elapsed().as_secs_f32();
                            paste::paste_into(target as _, &text);
                            log::take(
                                audio.len() as f32 / audio::WHISPER_RATE as f32,
                                if use_accurate { "accurate" } else { "fast" },
                                skipped_tail,
                                stt_s,
                                released.elapsed().as_secs_f32(),
                            );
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
