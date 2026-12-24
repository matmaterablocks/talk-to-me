//! Talk To Me (Rust). Hold the talk keys (Ctrl+Win unless you choose others), speak, release: the words are pasted where you were typing.
//!
//! See docs/RUST-PORT.md for how it compares with the Python app it replaces.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod bench;
mod config;
#[cfg(windows)]
mod health;
mod keys;
mod log;
mod migrate;
mod repeats;
mod stt;
mod text;

#[cfg(windows)]
mod crashlog;
#[cfg(windows)]
mod fixword;
#[cfg(windows)]
mod hotkey;
#[cfg(windows)]
mod keypick;
#[cfg(windows)]
mod models;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod paste;
#[cfg(windows)]
mod policy;
#[cfg(windows)]
mod scratch;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod update;

/// The end of `text`, at most `max` characters, starting at a word ("…" in front when cut).
#[cfg_attr(not(windows), allow(dead_code))]
fn last_words(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max {
        return text.to_string();
    }
    let tail: String = text.chars().skip(n - max).collect();
    let tail = match tail.split_once(' ') {
        Some((_, rest)) if !rest.is_empty() => rest.to_string(),
        _ => tail,
    };
    format!("\u{2026}{tail}")
}

/// Loudest sample (0 = silence, 1 = full scale).
#[cfg_attr(not(windows), allow(dead_code))]
fn peak(audio: &[f32]) -> f32 {
    audio.iter().fold(0f32, |m, x| m.max(x.abs()))
}

/// Which model a take goes through: Fast, or Accurate except for short phrases (unless Full accurate).
fn pick_accurate(cfg: &config::Config, have_accurate: bool, samples: usize) -> bool {
    have_accurate
        && cfg.mode == "accurate"
        && (cfg.full_accurate || samples as f32 >= cfg.accurate_short_seconds * audio::WHISPER_RATE as f32)
}

/// A CPU that needs longer than this for a short take with Fast gets Light instead (light = "auto").
/// Two-core tablets need several seconds; a six-core laptop about 1 s.
#[cfg_attr(not(windows), allow(dead_code))]
const SLOW_CPU_SECONDS: f32 = 1.5;

/// How much longer Fast takes than Light on a short take on the same CPU (1.70 s vs 0.38 s on two cores of an
/// EPYC 7763), to judge a PC before Fast is downloaded.
#[cfg_attr(not(windows), allow(dead_code))]
const FAST_VS_LIGHT: f32 = 4.5;

/// Without a graphics card: Light (true) or Fast (false). None: "auto" and this CPU hasn't been timed yet.
#[cfg_attr(not(windows), allow(dead_code))]
fn pick_light(cfg: &config::Config) -> Option<bool> {
    match cfg.light.as_str() {
        "on" => Some(true),
        "off" => Some(false),
        // Your own model in fast_model: use that.
        _ if cfg.fast_model.file_name() != config::Config::default().fast_model.file_name() => Some(false),
        _ if cfg.cpu_fast_seconds > 0.0 => Some(cfg.cpu_fast_seconds > SLOW_CPU_SECONDS),
        _ => None,
    }
}

/// True when a mouse button went down since the last call (`was` keeps left/right/middle).
#[cfg(windows)]
fn new_click(was: &mut [bool; 3]) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    let mut clicked = false;
    for (i, vk) in [0x01, 0x02, 0x04].into_iter().enumerate() {
        let now = unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0;
        clicked |= now && !was[i];
        was[i] = now;
    }
    clicked
}

/// How long since the last keyboard or mouse input anywhere in Windows.
#[cfg(windows)]
fn user_idle() -> std::time::Duration {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return std::time::Duration::ZERO;
    }
    std::time::Duration::from_millis(unsafe { GetTickCount() }.wrapping_sub(info.dwTime) as u64)
}

/// Whether the Accurate model is loaded (it can arrive after start, once downloaded).
#[cfg(windows)]
static HAS_ACCURATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
fn main() {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--bench") {
        std::process::exit(bench::run(&args[1..]));
    }
    crashlog::install();
    if crashlog::was_relaunched() {
        // The copy that stopped is still finishing (and the graphics driver may be resetting): give it a moment.
        std::thread::sleep(Duration::from_secs(3));
    }
    // One copy at a time: opening it again (the desktop icon) restarts it, like the Python app.
    if std::env::var_os("TTM_NO_MUTEX").is_none() && !ui::take_over_from_running_copy() {
        log::note("another copy didn't close within 8 s; exiting");
        crashlog::exit(1);
    }
    // First start after the Python app: bring its settings along (writes the settings file).
    if config::is_new() {
        migrate::run();
    }

    let first_cfg = config::load();
    let double_tap = first_cfg.double_tap_handsfree;
    let talk_keys = config::talk_keys(&first_cfg);
    update::AUTO.store(first_cfg.auto_update, std::sync::atomic::Ordering::Relaxed);
    update::start(first_cfg.update_repo.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    let tx_models = tx.clone();
    // Models load here while the tray icon and pill come up on the main thread.
    std::thread::spawn(move || {
        let mut cfg = first_cfg;
        log::note(&format!(
            "Talk To Me (Rust) {} starting{}",
            update::VERSION,
            if crashlog::was_relaunched() {
                " (restarted itself after stopping unexpectedly)"
            } else if crashlog::quiet_start() {
                " (fresh start while you were away)"
            } else {
                ""
            }
        ));
        // A dedicated graphics card runs both models; without one everything runs on the CPU through Fast,
        // or through the smaller Light on slow ones (Accurate's big model takes several seconds a take on a CPU).
        let gpu = stt::GPU_BUILD && cfg.use_gpu && (cfg.gpu_device >= 0 || stt::has_dedicated_gpu());
        let mut run_cfg = cfg.clone();
        run_cfg.use_gpu = gpu;
        log::note(if gpu { "using the graphics card" } else { "no graphics card in use: CPU, Fast or Light" });
        let load = |c: &config::Config, path: &std::path::Path| {
            let t = Instant::now();
            let r = stt::Transcriber::load(c, path);
            match &r {
                Ok(_) => log::note(&format!("loaded {} in {:.2} s", path.display(), t.elapsed().as_secs_f32())),
                Err(e) => log::note(e),
            }
            r.ok()
        };
        let (fast_path, light_path) = (cfg.fast_model.clone(), cfg.light_model.clone());
        let small_path = |light: bool| if light { &light_path } else { &fast_path };
        let small_model = |light: bool| if light { &models::LIGHT } else { &models::FAST };
        // The small model (Fast, or Light) is needed before anything works: fetch it now (first start), showing
        // progress in the pill. Gives back which one it got: if Light can't be had (offline, IT policy), Fast will do.
        let fetch_small = |light: bool| -> bool {
            let mut attempt = 0u32;
            loop {
                let mut status = |s: &str| ui::show(&format!("\u{2B07}  {s}"), ui::AMBER);
                let mut get = |light: bool| {
                    models::ensure(small_model(light), small_path(light), &mut status, &|| false)
                        .map(|()| light)
                        .inspect_err(|e| log::note(e))
                };
                let got = get(light);
                match if light { got.or_else(|_| get(false)) } else { got } {
                    Ok(got) => return got,
                    Err(_) => {
                        attempt += 1;
                        let wait = 30 * attempt.min(10) as u64;
                        ui::show(
                            &format!("Talk To Me: couldn't get the speech model. Trying again in {wait} s"),
                            ui::AMBER,
                        );
                        std::thread::sleep(Duration::from_secs(wait));
                    }
                }
            }
        };
        let load_small = |light: bool| -> stt::Transcriber {
            if !crashlog::quiet_start() {
                ui::show("Loading speech model...", ui::AMBER);
            }
            load(&run_cfg, small_path(light)).unwrap_or_else(|| {
                ui::show("Talk To Me: speech model didn't load (see the log)", ui::AMBER);
                std::thread::sleep(Duration::from_secs(8));
                crashlog::exit(1)
            })
        };
        // `fast` is the small model in use: Fast, or Light on a slow PC without a graphics card.
        let picked = if gpu { Some(false) } else { pick_light(&cfg) };
        // Not timed yet: time whichever is here already, else Light (the smaller download).
        let mut light = fetch_small(picked.unwrap_or(!models::present(&models::FAST, &fast_path)));
        let mut fast = load_small(light);
        if picked.is_none() {
            let secs = {
                let factor = if light { FAST_VS_LIGHT } else { 1.0 };
                fast.time_short_take(SLOW_CPU_SECONDS / factor) * factor
            };
            cfg.cpu_fast_seconds = secs;
            config::save(&cfg);
            let want = secs > SLOW_CPU_SECONDS;
            log::note(&format!(
                "this CPU: about {secs:.1} s for a short take with Fast, so using {}",
                if want { "Light" } else { "Fast" }
            ));
            if want != light {
                let got = fetch_small(want);
                if got != light {
                    light = got;
                    fast = load_small(light);
                }
            }
        }
        let slow_cpu = !gpu && cfg.cpu_fast_seconds > SLOW_CPU_SECONDS;
        let cuts = if slow_cpu { &audio::CUTS_SLOW_CPU } else { &audio::CUTS };
        // Switched to Fast or Light in the tray, once its file is here: loaded between takes.
        let mut small_pending: Option<bool> = None;
        let mut small_downloading = [false; 2]; // Fast, Light
                                                // Accurate: loaded now if it's here, otherwise fetched in the background (Fast handles every take
                                                // until it arrives).
        let accurate_path = cfg.accurate_model.clone();
        let mut accurate = None;
        if gpu {
            if accurate_path.file_name().and_then(|n| n.to_str()) != Some(models::ACCURATE.file)
                || models::present(&models::ACCURATE, &accurate_path)
            {
                accurate = if accurate_path.is_file() { load(&run_cfg, &accurate_path) } else { None };
            } else {
                *ui::ACCURATE_NOTE.lock().unwrap() = "downloading".into();
                let path = accurate_path.clone();
                let tx = tx_models.clone();
                std::thread::spawn(move || {
                    let mut attempt = 0u32;
                    loop {
                        let mut status = |s: &str| {
                            if let Some(pct) = s.split(": ").nth(1).and_then(|p| p.split('%').next()) {
                                *ui::ACCURATE_NOTE.lock().unwrap() = format!("downloading {pct}%");
                            }
                        };
                        match models::ensure(&models::ACCURATE, &path, &mut status, &|| false) {
                            Ok(()) => {
                                let _ = tx.send(hotkey::Event::AccurateReady);
                                return;
                            }
                            Err(e) => {
                                log::note(&e);
                                *ui::ACCURATE_NOTE.lock().unwrap() = "couldn't download, retrying".into();
                                attempt += 1;
                                std::thread::sleep(Duration::from_secs(60 * attempt.min(30) as u64));
                            }
                        }
                    }
                });
            }
        } else {
            *ui::ACCURATE_NOTE.lock().unwrap() = "needs a graphics card".into();
        }
        let mut accurate_pending = false;
        // The Python app's own models (~2 GB) aren't needed once this app's are in place.
        let cleanup_python_models = || {
            if !config::path().ends_with("config.json") {
                migrate::remove_python_models(&config::models_dir());
            }
        };
        if !gpu || accurate.is_some() {
            cleanup_python_models();
        }
        // words.txt / fixes.txt next to the settings file (re-read when they change; a stat call per take).
        let lists = text::LISTS.get_or_init(|| text::PersonalLists::new(&config::app_dir(), cfg.max_hint_chars));
        let text_options = |cfg: &config::Config| text::TextOptions {
            remove_fillers: cfg.remove_fillers,
            fix_numbers: cfg.fix_numbers,
            voice_punctuation: cfg.voice_punctuation,
            voice_formatting: cfg.voice_formatting,
            auto_numbered_lists: cfg.auto_numbered_lists,
            rich_paste: cfg.rich_paste,
        };
        let mic = match audio::Recorder::open(cfg.preroll_ms) {
            Ok(m) => m,
            Err(e) => {
                log::note(&format!("mic: {e}"));
                ui::show("Talk To Me: no microphone found", ui::AMBER);
                std::thread::sleep(Duration::from_secs(8));
                crashlog::exit(1)
            }
        };
        ui::hide();

        // Keeps the GPU clocked up while you hold the keys: the worker itself runs tiny passes on the
        // model the take will most likely use, between events (see stt::Transcriber::pulse).
        let keep_awake = gpu && cfg.keep_gpu_awake;
        let gap = Duration::from_millis(cfg.keep_awake_gap_ms);
        let mut held_since: Option<Instant> = None;
        let mut shown_secs = 0u64;
        let mut hands_free = false;
        let mut to_scratch = false; // Alt with the talk keys: this take goes to the scratchpad
        let pill_color = |scratch: bool| if scratch { ui::GREEN } else { ui::CORAL };
        // Mouse buttons are polled while hands-free (a few microseconds; no mouse hook needed).
        let mut buttons = [false; 3];
        let limit = Duration::from_secs_f32(cfg.tap_limit_minutes.max(0.5) * 60.0);

        HAS_ACCURATE.store(accurate.is_some(), Ordering::Relaxed);
        let fast_now = |cfg: &config::Config| cfg.mode == "fast" || !HAS_ACCURATE.load(Ordering::Relaxed);
        // Tray checkmarks + hover text follow the current mode.
        let publish = move |cfg: &config::Config, light: bool| {
            let fast = fast_now(cfg);
            let mut status = ui::STATUS.lock().unwrap();
            *status = ui::Status {
                fast,
                light,
                cpu_only: !gpu,
                full_accurate: cfg.full_accurate,
                has_accurate: HAS_ACCURATE.load(Ordering::Relaxed),
                double_tap: cfg.double_tap_handsfree,
                same_window: cfg.paste_only_same_window,
                live_preview: cfg.live_preview,
                voice_formatting: cfg.voice_formatting,
                voice_punctuation: cfg.voice_punctuation,
                auto_lists: cfg.auto_numbered_lists,
                // Paused lives on the hook thread; keep whatever it last set.
                paused: status.paused,
                auto_update: cfg.auto_update,
            };
            update::AUTO.store(cfg.auto_update, Ordering::Relaxed);
            let tip = status.tip();
            drop(status);
            ui::set_tray_tip(tip);
        };
        publish(&cfg, light);
        // "Listening" (or the hands-free hint), plus whole seconds held when the timer is on.
        let listening_label = move |cfg: &config::Config, secs: Option<u64>, hands_free: bool, to_scratch: bool| {
            let icon = if to_scratch {
                "\u{270E}"
            } else if fast_now(cfg) {
                "\u{26A1}"
            } else {
                "\u{25CF}"
            };
            let what = match (hands_free, to_scratch) {
                (true, true) => "Hands-free \u{2192} scratchpad",
                (true, false) => "Hands-free \u{2014} any key or click stops",
                (false, true) => "Listening \u{2192} scratchpad",
                (false, false) => "Listening",
            };
            match secs {
                Some(s) => format!("{icon}  {what}  {s} s"),
                None => format!("{icon}  {what}"),
            }
        };
        // Long takes: parts already transcribed while you kept talking, and where the unsent audio starts.
        let mut parts: Vec<String> = Vec::new();
        let mut committed = 0usize;
        let mut last_cut_check = Instant::now();
        // Live preview (long takes): the last words heard so far, and when the last preview pass ran.
        let mut preview: Option<(String, String)> = None; // (pill line, everything heard so far)
        let mut last_preview = Instant::now();
        let mut target = 0usize;
        let mut target_focus = 0usize;
        let mut cancelled = false;
        let switch = |cfg: &mut config::Config, fast: bool| {
            cfg.mode = if fast { "fast".into() } else { "accurate".into() };
            config::save(cfg);
            publish(cfg, false);
            let label = if fast_now(cfg) { "\u{26A1}  Fast" } else { "\u{25CF}  Accurate" };
            ui::flash(label, ui::CORAL, 1200);
        };
        let started = Instant::now();
        let mut last_health = Instant::now();
        let mut last_idle_tick = std::time::SystemTime::now();
        let mut takes = 0u32;
        let mut model_reloads = 0u32;
        // A take came out far too short (Some(was it Accurate)): refresh the mic and that model while idle.
        let mut suspect: Option<bool> = None;
        let mut restart_tried: Option<Instant> = None;
        let mut last_take_at = Instant::now();
        let mut models_loaded_at = Instant::now();
        // Loads a model again on a fresh GPU context and swaps it in (the old one stays until the new one loads).
        let reload = |which_accurate: bool,
                      light: bool,
                      fast: &mut stt::Transcriber,
                      accurate: &mut Option<stt::Transcriber>|
         -> bool {
            let path = if which_accurate { &accurate_path } else { small_path(light) };
            match (which_accurate, load(&run_cfg, path)) {
                (true, Some(m)) if accurate.is_some() => {
                    *accurate = Some(m);
                    true
                }
                (false, Some(m)) => {
                    *fast = m;
                    true
                }
                _ => false,
            }
        };
        loop {
            if held_since.is_none() {
                update::BUSY.store(false, Ordering::Relaxed);
                if accurate_pending {
                    // Accurate arrived during a take; load it now that you've finished.
                    accurate_pending = false;
                    ui::show("Loading the Accurate model...", ui::AMBER);
                    accurate = load(&run_cfg, &accurate_path);
                    ui::hide();
                    if accurate.is_some() {
                        ui::ACCURATE_NOTE.lock().unwrap().clear();
                        HAS_ACCURATE.store(true, Ordering::Relaxed);
                        publish(&cfg, light);
                        if cfg.mode == "accurate" {
                            ui::flash("\u{25CF}  Accurate is ready", ui::CORAL, 2000);
                        }
                        cleanup_python_models();
                    }
                }
                if let Some(want) = small_pending.take().filter(|&w| w != light) {
                    let name = if want { "Light" } else { "Fast" };
                    ui::show(&format!("Loading {name}..."), ui::AMBER);
                    if let Some(m) = load(&run_cfg, small_path(want)) {
                        fast = m;
                        light = want;
                        publish(&cfg, light);
                        ui::flash(&format!("\u{26A1}  {name}"), ui::CORAL, 1200);
                    } else {
                        ui::hide();
                    }
                }
            }
            let ev = match held_since {
                Some(since) => {
                    match rx.recv_timeout(if keep_awake { gap } else { Duration::from_millis(100) }) {
                        Ok(ev) => ev,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                            if hands_free
                                && (since.elapsed() >= limit
                                    || (new_click(&mut buttons) && !ui::mouse_on_overlay())) =>
                        {
                            // A mouse click stops hands-free (the click still goes through). And a forgotten
                            // hands-free take must not record a whole meeting: stop and transcribe.
                            hotkey::FORCE_IDLE.store(true, std::sync::atomic::Ordering::Relaxed);
                            hotkey::Event::StopHandsFree
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            let secs = since.elapsed().as_secs();
                            let left = limit.saturating_sub(since.elapsed()).as_secs();
                            let counting_down = hands_free && left < 30;
                            if counting_down {
                                if left + 1 != shown_secs {
                                    shown_secs = left + 1;
                                    ui::show(&format!("\u{25CF}  Stops in {} s", left + 1), ui::AMBER);
                                }
                            } else if cfg.show_timer && secs != shown_secs {
                                shown_secs = secs;
                                match &preview {
                                    Some((words, full)) => ui::show_preview(&format!("{words}  {secs} s"), full),
                                    None => ui::show(
                                        &listening_label(&cfg, Some(secs), hands_free, to_scratch),
                                        pill_color(to_scratch),
                                    ),
                                }
                            }
                            let samples = (since.elapsed().as_secs_f32() * audio::WHISPER_RATE as f32) as usize;
                            let use_accurate = pick_accurate(&cfg, accurate.is_some(), samples);
                            // A long take: once 20 s (10 on a slow CPU) are waiting, transcribe up to the next pause now, so
                            // only the last part is left when you let go (each pass costs about the same).
                            let cut = if !cancelled && last_cut_check.elapsed() >= Duration::from_millis(250) {
                                last_cut_check = Instant::now();
                                mic.next_cut(committed, cuts)
                            } else {
                                None
                            };
                            // (Not on a slow CPU: a preview pass there would hold up the real one.)
                            let preview_due = cfg.live_preview
                                && !slow_cpu
                                && !cancelled
                                && since.elapsed().as_secs_f32() >= cfg.live_preview_after_seconds
                                && last_preview.elapsed() >= Duration::from_millis(1000);
                            if let Some(cut) = cut {
                                let engine = match (use_accurate, accurate.as_mut()) {
                                    (true, Some(a)) => a,
                                    _ => &mut fast,
                                };
                                let chunk = mic.segment(committed, cut);
                                committed = cut;
                                if peak(&chunk) >= 0.01 {
                                    let t = Instant::now();
                                    engine.set_prompt(&lists.hint(), &parts.join(" "));
                                    match engine.transcribe(&chunk) {
                                        Ok(p) if !p.is_empty() => parts.push(p),
                                        Ok(_) => {}
                                        Err(e) => log::note(&format!("early pass failed: {e}")),
                                    }
                                    eprintln!(
                                        "early part {:.1} s -> {:.2} s",
                                        chunk.len() as f32 / audio::WHISPER_RATE as f32,
                                        t.elapsed().as_secs_f32()
                                    );
                                }
                            } else if preview_due {
                                // Live preview: a quick Fast pass on what hasn't been sent yet (at most the
                                // last 15 s), shown after the parts already done. Rough; never pasted.
                                last_preview = Instant::now();
                                let tail = mic.recent(committed, 15.0);
                                if tail.len() >= audio::WHISPER_RATE as usize / 2 && peak(&tail) >= 0.01 {
                                    fast.set_prompt("", &parts.join(" "));
                                    if let Ok(heard) = fast.transcribe(&tail) {
                                        let all = repeats::collapse(&format!("{} {heard}", parts.join(" ")));
                                        let words = last_words(all.trim(), 48);
                                        if !words.is_empty() && !counting_down {
                                            let icon = if to_scratch {
                                                "\u{270E}"
                                            } else if fast_now(&cfg) {
                                                "\u{26A1}"
                                            } else {
                                                "\u{25CF}"
                                            };
                                            let words = format!("{icon}  {words}");
                                            let full = all.trim().to_string();
                                            match cfg.show_timer {
                                                true => ui::show_preview(&format!("{words}  {secs} s"), &full),
                                                false => ui::show_preview(&words, &full),
                                            }
                                            preview = Some((words, full));
                                        }
                                    }
                                }
                            } else if keep_awake {
                                match (use_accurate, accurate.as_mut()) {
                                    (true, Some(a)) => a.pulse(),
                                    _ => fast.pulse(),
                                }
                            }
                            continue;
                        }
                        Err(_) => break,
                    }
                }
                // Idle: every 2 s, make sure the mic is still alive (reopen it if its stream died or stalled,
                // or after sleep), and once an hour write a health line. Nothing here runs while you talk.
                _ => match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(ev) => ev,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let now = std::time::SystemTime::now();
                        // Asleep in between: the 2 s wait took far longer by the wall clock.
                        let slept = now.duration_since(last_idle_tick).map(|d| d.as_secs() > 30).unwrap_or(false);
                        last_idle_tick = now;
                        let idle = last_take_at.elapsed();
                        // Every few hours, once you've stepped away (no take for 15 min and no keyboard or mouse for
                        // 10), the whole app quietly starts afresh, like turning it off and on: whatever went stale
                        // (mic, GPU, Windows' hooks) starts new. It takes a few seconds and shows nothing.
                        if cfg.auto_restart_hours > 0.0
                            && started.elapsed().as_secs_f32() >= cfg.auto_restart_hours * 3600.0
                            && idle >= Duration::from_secs(15 * 60)
                            && user_idle() >= Duration::from_secs(10 * 60)
                            && restart_tried.is_none_or(|t| t.elapsed() >= Duration::from_secs(600))
                        {
                            log::note(&format!(
                                "fresh start while you're away (up {:.1} h); {}",
                                started.elapsed().as_secs_f32() / 3600.0,
                                health::line(started.elapsed(), takes, mic.reopens.get(), model_reloads)
                            ));
                            restart_tried = Some(Instant::now());
                            crashlog::restart(true);
                            continue; // the new copy closes this one as it starts
                        }
                        if let Some(was_accurate) = suspect.take() {
                            mic.keep_alive(Some("a take came out too short"));
                            if reload(was_accurate, light, &mut fast, &mut accurate) {
                                model_reloads += 1;
                            }
                        } else if slept {
                            mic.keep_alive(Some("woke from sleep"));
                        } else if idle >= Duration::from_secs(30 * 60)
                            && mic.opened_ago() >= Duration::from_secs(30 * 60)
                        {
                            // After half an hour without a take, start the mic and models afresh (as if the app had
                            // just started), so the next take never meets a stream or GPU context that went stale
                            // overnight. The mic takes ~0.1 s; the models a few seconds, every 4 hours at most.
                            mic.keep_alive(Some("idle refresh"));
                            if models_loaded_at.elapsed() >= Duration::from_secs(4 * 3600) {
                                models_loaded_at = Instant::now();
                                let a = accurate.is_some() && reload(true, light, &mut fast, &mut accurate);
                                let f = reload(false, light, &mut fast, &mut accurate);
                                log::note(&format!("idle refresh: models reloaded (fast {f}, accurate {a})"));
                                model_reloads += 1;
                            }
                        } else {
                            mic.keep_alive(None);
                        }
                        if last_health.elapsed() >= Duration::from_secs(3600) {
                            last_health = Instant::now();
                            log::note(&health::line(started.elapsed(), takes, mic.reopens.get(), model_reloads));
                        }
                        continue;
                    }
                    Err(_) => break,
                },
            };
            last_idle_tick = std::time::SystemTime::now();
            match ev {
                hotkey::Event::AccurateReady => accurate_pending = true,
                hotkey::Event::CheckUpdates => update::check(cfg.update_repo.clone(), true),
                hotkey::Event::Start { target: hwnd, focus } => {
                    update::BUSY.store(true, Ordering::Relaxed);
                    update::mark_take();
                    target = hwnd;
                    target_focus = focus;
                    cancelled = false;
                    hands_free = false;
                    let mic_ok = mic.start();
                    parts.clear();
                    committed = 0;
                    preview = None;
                    held_since = Some(Instant::now());
                    shown_secs = 0;
                    to_scratch = false;
                    if mic_ok {
                        ui::show(&listening_label(&cfg, cfg.show_timer.then_some(0), false, false), ui::CORAL);
                    } else {
                        ui::show("\u{1F3A4}  Can't hear the microphone \u{2014} is one plugged in?", ui::AMBER);
                    }
                }
                hotkey::Event::HandsFree => {
                    if held_since.is_some() && !cancelled {
                        hands_free = true;
                        new_click(&mut buttons); // only clicks from now on count
                        let secs = held_since.map(|t| t.elapsed().as_secs());
                        ui::show(
                            &listening_label(&cfg, secs.filter(|_| cfg.show_timer), true, to_scratch),
                            pill_color(to_scratch),
                        );
                    }
                }
                hotkey::Event::Cancel => {
                    hands_free = false;
                    if held_since.take().is_some() {
                        mic.stop();
                        if !cancelled {
                            ui::hide(); // (a speed switch leaves its notice up)
                        }
                    }
                }
                // Without a graphics card the choice is Fast or Light: remember it, fetch the model if it isn't
                // here yet (the current one keeps working meanwhile), then switch between takes.
                hotkey::Event::Toggle | hotkey::Event::SetFast(_) | hotkey::Event::SetLight if !gpu => {
                    let want = match ev {
                        hotkey::Event::Toggle => {
                            cancelled = true;
                            cfg.light != "on" && (cfg.light == "off" || !light)
                        }
                        hotkey::Event::SetLight => true,
                        _ => false,
                    };
                    cfg.light = if want { "on" } else { "off" }.into();
                    config::save(&cfg);
                    let path = small_path(want).clone();
                    if want == light || path.is_file() {
                        small_pending = Some(want);
                        if want == light {
                            ui::flash(if light { "\u{26A1}  Light" } else { "\u{26A1}  Fast" }, ui::CORAL, 1200);
                        }
                        continue;
                    }
                    let model = small_model(want);
                    ui::flash(&format!("\u{2B07}  Getting {}, one moment", model.name), ui::AMBER, 2500);
                    if std::mem::replace(&mut small_downloading[want as usize], true) {
                        continue;
                    }
                    let tx = tx_models.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = models::ensure(model, &path, &mut |_| {}, &|| false) {
                            log::note(&e);
                            ui::flash(&format!("Couldn't download {} (see the log)", model.name), ui::AMBER, 4000);
                        }
                        let _ = tx.send(hotkey::Event::SmallReady(want));
                    });
                }
                hotkey::Event::SetLight => {} // only offered without a graphics card
                // Unless you changed your mind while it downloaded.
                hotkey::Event::SmallReady(got) => {
                    small_downloading[got as usize] = false;
                    if (cfg.light == "on") == got && small_path(got).is_file() {
                        small_pending = Some(got);
                    }
                }
                hotkey::Event::Toggle => {
                    cancelled = true;
                    let to_fast = cfg.mode != "fast";
                    switch(&mut cfg, to_fast);
                }
                hotkey::Event::SetFast(fast) => switch(&mut cfg, fast),
                hotkey::Event::Flip(setting) => {
                    use ui::Setting::*;
                    let flag = match setting {
                        FullAccurate => &mut cfg.full_accurate,
                        DoubleTap => &mut cfg.double_tap_handsfree,
                        SameWindow => &mut cfg.paste_only_same_window,
                        LivePreview => &mut cfg.live_preview,
                        VoiceFormatting => &mut cfg.voice_formatting,
                        VoicePunctuation => &mut cfg.voice_punctuation,
                        AutoLists => &mut cfg.auto_numbered_lists,
                        AutoUpdate => &mut cfg.auto_update,
                    };
                    *flag = !*flag;
                    config::save(&cfg);
                    publish(&cfg, light);
                }
                hotkey::Event::TalkKeys(keys) => {
                    log::note(&format!("talk keys are now {keys}"));
                    cfg.talk_keys = keys;
                    config::save(&cfg);
                }
                hotkey::Event::ToScratch => {
                    if held_since.is_some() && !cancelled && !to_scratch {
                        to_scratch = true;
                        ui::show(&listening_label(&cfg, None, hands_free, true), ui::GREEN);
                    }
                }
                hotkey::Event::Stop | hotkey::Event::StopHandsFree => {
                    // Counted from the key-up itself: the hook holds Stop back ~50 ms to rule out a false key-up,
                    // which overlaps the release tail instead of adding to it.
                    let mut released = Instant::now();
                    if matches!(ev, hotkey::Event::Stop) {
                        let ms = hotkey::STOP_DELAY_MS.swap(0, Ordering::Relaxed).min(150);
                        released = released.checked_sub(Duration::from_millis(ms as u64)).unwrap_or(released);
                    }
                    // Hands-free ends on a key or click you reach for after you've finished talking: no tail.
                    let tail = if matches!(ev, hotkey::Event::StopHandsFree) { 0 } else { cfg.release_tail_ms as u64 };
                    hands_free = false;
                    let Some(since) = held_since.take() else { continue };
                    if cancelled {
                        mic.stop();
                        continue;
                    }
                    // Release tail: keep recording a moment in case the last word was still going, unless
                    // the mic shows you'd already stopped (decided 80 ms after key-up, like the Python app).
                    // The GPU stays busy through the tail too, so its clocks haven't dropped when the take starts.
                    let held = since.elapsed().as_secs_f32();
                    let likely_accurate =
                        pick_accurate(&cfg, accurate.is_some(), (held * audio::WHISPER_RATE as f32) as usize);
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
                    let probe = tail.min(80);
                    wait(released + Duration::from_millis(probe));
                    let skipped_tail = mic.quiet_now();
                    if !skipped_tail {
                        wait(released + Duration::from_millis(tail));
                    }
                    let (audio, total) = mic.stop_from(committed);
                    *audio::LAST_TAKE.lock().unwrap() = audio.clone(); // memory only: tray > Save my last recording
                    let (level_peak, level_rms) = audio::levels(&audio);
                    let early = std::mem::take(&mut parts);
                    if total < audio::WHISPER_RATE as usize / 4 {
                        ui::hide(); // accidental tap
                        continue;
                    }
                    // Silence (or a muted mic) left over: nothing to send. Same threshold as the Python app.
                    let silent = peak(&audio) < 0.01;
                    if silent && early.is_empty() {
                        ui::hide();
                        continue;
                    }
                    ui::show("\u{25CF}  Transcribing", ui::BLUE);
                    let t = Instant::now();
                    let use_accurate = pick_accurate(&cfg, accurate.is_some(), total);
                    let engine = match (use_accurate, accurate.as_mut()) {
                        (true, Some(a)) => a,
                        _ => &mut fast,
                    };
                    lists.refresh(); // picks up edits to words.txt / fixes.txt (two stat calls)
                    let hint = lists.hint();
                    let mut result = if silent {
                        Ok(String::new())
                    } else {
                        engine.set_prompt(&hint, &early.join(" "));
                        engine.transcribe(&audio)
                    };
                    takes += 1;
                    if let Err(e) = &result {
                        // The graphics card was reset under it (driver update, sleep, another app): load the model
                        // again on a fresh GPU context and try once more, instead of failing every take from now on.
                        log::note(&format!("transcribe failed: {e}; reloading the model"));
                        ui::show("\u{25CF}  Reloading the speech model...", ui::AMBER);
                        let path = if use_accurate { &accurate_path } else { small_path(light) };
                        if let Some(fresh) = load(&run_cfg, path) {
                            model_reloads += 1;
                            let engine = match (use_accurate, accurate.as_mut()) {
                                (true, Some(a)) => {
                                    *a = fresh;
                                    a
                                }
                                _ => {
                                    fast = fresh;
                                    &mut fast
                                }
                            };
                            engine.set_prompt(&hint, &early.join(" "));
                            result = engine.transcribe(&audio);
                        }
                    }
                    // A result far too short for the take ("And picker" from 8.5 s of talking, 12/11): try once more
                    // without the prompt (it can tip Whisper into a word or two from the word list and an early stop),
                    // keep whichever says more, and refresh the mic and this model before the next take in case
                    // either has gone bad. Only on such takes; normal ones never pay for it.
                    let audio_secs = audio.len() as f32 / audio::WHISPER_RATE as f32;
                    if let Ok(first) = &result {
                        let words = first.split_whitespace().count();
                        if !silent && audio_secs >= 3.0 && (words as f32) < audio_secs * 0.4 {
                            let engine = match (use_accurate, accurate.as_mut()) {
                                (true, Some(a)) => a,
                                _ => &mut fast,
                            };
                            let retry = engine.transcribe_without_prompt(&audio);
                            let n = match &retry {
                                Some(Ok(r)) => r.split_whitespace().count(),
                                _ => 0,
                            };
                            log::note(&format!(
                                "short result ({words} words for {audio_secs:.1} s): {}",
                                if retry.is_some() {
                                    format!("retry without the word list gave {n} words")
                                } else {
                                    "no prompt to drop".to_string()
                                }
                            ));
                            if n > words {
                                if let Some(r) = retry {
                                    result = r;
                                }
                            }
                            suspect = Some(use_accurate);
                        }
                    }
                    let model_name = match (use_accurate, light) {
                        (true, _) => "accurate",
                        (_, true) => "light",
                        _ => "fast",
                    };
                    let result = result.map(|last| {
                        let mut all = early.clone();
                        all.push(last);
                        let joined =
                            all.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
                        if early.is_empty() {
                            return joined;
                        }
                        // Each piece was checked on its own; a piece can still repeat the end of the one
                        // before it (noise in a pause), or a loop can be spread over several pieces.
                        let whole = repeats::collapse(&joined);
                        if whole.split_whitespace().ne(joined.split_whitespace()) {
                            log::note("repeats across a long take's pieces: removed");
                        }
                        whole
                    });
                    ui::hide();
                    let secs = total as f32 / audio::WHISPER_RATE as f32;
                    match result {
                        Ok(raw) if !text::is_junk(&raw, secs, &hint) => {
                            let (mut text, html) = text::process(&raw, &text_options(&cfg), |t| lists.fix(t));
                            if text.is_empty() {
                                continue;
                            }
                            *fixword::LAST_TEXT.lock().unwrap() = text.clone();
                            eprintln!(
                                "{secs:.1} s audio ({} early parts) -> {:.2} s ({})",
                                early.len(),
                                t.elapsed().as_secs_f32(),
                                model_name
                            );
                            let stt_s = t.elapsed().as_secs_f32();
                            let (went, sent) = if to_scratch {
                                paste::set_clipboard(text.trim_matches(['\n', ' ']), html.as_deref(), true);
                                scratch::append(&text);
                                (paste::Pasted::Here, Some(Instant::now()))
                            } else {
                                if cfg.add_trailing_space && !text.ends_with(['\n', ' ']) {
                                    text.push(' ');
                                }
                                let back_to = if cfg.paste_only_same_window { target } else { 0 };
                                paste::paste_into(back_to as _, target_focus as _, &text, html.as_deref())
                            };
                            if let paste::Pasted::WindowGone = went {
                                scratch::append(&text);
                                ui::flash(
                                    "\u{270E}  That window closed \u{2014} text is in the scratchpad",
                                    ui::GREEN,
                                    3000,
                                );
                            }
                            log::take(
                                secs,
                                early.len(),
                                model_name,
                                skipped_tail,
                                stt_s,
                                sent.map(|t| (t - released).as_secs_f32()).unwrap_or(-1.0),
                                text.split_whitespace().count(),
                                level_peak,
                                level_rms,
                            );
                            last_take_at = Instant::now();
                        }
                        Ok(_) => {}
                        Err(e) => log::note(&format!("transcribe failed: {e}")),
                    }
                }
            }
        }
    });
    hotkey::run(tx, double_tap, talk_keys);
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
    fn preview_shows_last_words() {
        assert_eq!(last_words("short one", 48), "short one");
        assert_eq!(last_words("alpha beta gamma delta", 12), "\u{2026}gamma delta");
    }

    #[test]
    fn slow_cpus_get_light() {
        let mut cfg = config::Config::default();
        assert_eq!(pick_light(&cfg), None); // not timed yet
        cfg.cpu_fast_seconds = 5.0;
        assert_eq!(pick_light(&cfg), Some(true));
        cfg.cpu_fast_seconds = 1.0;
        assert_eq!(pick_light(&cfg), Some(false));
        cfg.light = "on".into(); // picked by hand
        assert_eq!(pick_light(&cfg), Some(true));
        cfg.cpu_fast_seconds = 5.0;
        cfg.light = "off".into();
        assert_eq!(pick_light(&cfg), Some(false));
        cfg.light = "auto".into();
        cfg.fast_model = "my-voice.bin".into();
        assert_eq!(pick_light(&cfg), Some(false));
    }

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
