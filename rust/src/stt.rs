//! Speech to text with whisper.cpp (whisper-rs). The model is loaded once and warmed up at start,
//! so the first take is as fast as the rest.

use crate::config::Config;

pub const GPU_BUILD: bool = cfg!(any(feature = "cuda", feature = "vulkan"));

#[cfg(feature = "whisper")]
pub struct Transcriber {
    ctx: whisper_rs::WhisperContext,
    state: whisper_rs::WhisperState,
    threads: i32,
    pub trim: bool,
    /// The shortest window `trim` goes down to, in seconds.
    min_window: f32,
    pub fallback: bool,
    language: String,
    /// The settings file's initial_prompt: used when the word list is empty.
    base_prompt: String,
    prompt: String,
}

#[cfg(feature = "whisper")]
impl Transcriber {
    pub fn load(cfg: &Config, model: &std::path::Path) -> Result<Self, String> {
        use whisper_rs::{WhisperContext, WhisperContextParameters};
        static HOOKS: std::sync::Once = std::sync::Once::new();
        HOOKS.call_once(whisper_rs::install_logging_hooks); // keep whisper.cpp's chatter out of the console
        let mut params = WhisperContextParameters::default();
        let gpu = cfg.use_gpu && GPU_BUILD;
        params.use_gpu(gpu);
        params.flash_attn = gpu && cfg.flash_attn;
        params.gpu_device(if cfg.gpu_device >= 0 { cfg.gpu_device } else { pick_gpu() });
        let ctx = WhisperContext::new_with_params(model, params)
            .map_err(|e| format!("couldn't load model {}: {e}", model.display()))?;
        let state = ctx.create_state().map_err(|e| e.to_string())?;
        let threads = if cfg.threads > 0 { cfg.threads as i32 } else { physical_cores() };
        let mut t = Self {
            ctx,
            state,
            threads,
            trim: cfg.trim_encoder,
            // 8 s made Light 20% quicker on short takes with the same words (48 clips, clean and noisy).
            min_window: if model == cfg.light_model { 8.0 } else { 10.0 },
            fallback: false,
            language: cfg.language.clone(),
            base_prompt: cfg.initial_prompt.clone(),
            prompt: cfg.initial_prompt.clone(),
        };
        let _ = t.transcribe(&vec![0.0; crate::audio::WHISPER_RATE as usize]); // warm-up
        Ok(t)
    }

    /// Seconds a short take needs on this PC: the best of up to 3 tries, so a busy moment doesn't count
    /// against it. Stops as soon as it's clearly under or over `limit`.
    pub fn time_short_take(&mut self, limit: f32) -> f32 {
        let silence = vec![0.0; crate::audio::WHISPER_RATE as usize];
        let mut best = f32::INFINITY;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let _ = self.pass(&silence, "", 0.0);
            best = best.min(t.elapsed().as_secs_f32());
            if best < limit || best > limit * 2.0 {
                break;
            }
        }
        best
    }

    /// A second working state on this model that only runs the encoder, to keep a laptop GPU at full
    /// clock while you talk (they idle at ~300 MHz and take a moment to ramp up). Same trick as the
    /// Python app's keep_gpu_awake. None on CPU builds.
    pub fn warmer(&self) -> Option<Warmer> {
        if !GPU_BUILD {
            return None;
        }
        let state = self.ctx.create_state().ok()?;
        Some(Warmer { state })
    }

    /// Whisper's initial prompt for the next pass: the word-list hint (empty = the settings file's
    /// initial_prompt), then the end of what this take has said so far, like the Python app.
    pub fn set_prompt(&mut self, hint: &str, context: &str) {
        self.prompt = prompt_text(if hint.is_empty() { &self.base_prompt } else { hint }, context);
    }

    /// The same take again without the prompt (word list + context), for a result that came out far too short
    /// for its length: a prompt can tip Whisper into writing a word or two from it and stopping. None when there
    /// was no prompt (it would come out the same).
    pub fn transcribe_without_prompt(&mut self, audio: &[f32]) -> Option<Result<String, String>> {
        if self.prompt.is_empty() {
            return None;
        }
        let prompt = std::mem::take(&mut self.prompt);
        let r = self.transcribe(audio);
        self.prompt = prompt;
        Some(r)
    }

    pub fn transcribe(&mut self, audio: &[f32]) -> Result<String, String> {
        use crate::repeats::{self, Repeat};
        let prompt = std::mem::take(&mut self.prompt);
        let first = self.pass(audio, &prompt, 0.0);
        self.prompt = prompt;
        let (text, stopped) = first?;
        let secs = audio.len() as f32 / crate::audio::WHISPER_RATE as f32;
        match if stopped { Some(Repeat::Loop) } else { repeats::check(&text) } {
            None => Ok(text),
            // A phrase said twice back to back: drop the extra copy, no second pass.
            Some(Repeat::Doubled) => {
                crate::log::note(&format!("doubled phrase in a {secs:.1} s pass: removed"));
                Ok(repeats::collapse(&text))
            }
            // Whisper stuck in a loop (background noise often sets it off): one more pass, sampling a little
            // and without the prompt, which can feed the loop, since the loop may have swallowed what came
            // after it. If that loops too, keep the first pass with the repeats taken out.
            Some(Repeat::Loop) => {
                let (retry, retry_stopped) = self.pass(audio, "", 0.2).unwrap_or_default();
                let fixed = !retry.is_empty() && !retry_stopped && repeats::check(&retry) != Some(Repeat::Loop);
                crate::log::note(&format!(
                    "repeat loop in a {secs:.1} s pass{}: {}",
                    if stopped { " (stopped early)" } else { "" },
                    if fixed { "retry fixed it" } else { "repeats removed" }
                ));
                Ok(repeats::collapse(if fixed { &retry } else { &text }))
            }
        }
    }

    /// One whisper.cpp pass. Also says whether it was stopped early for looping (see `stop_loops`).
    fn pass(&mut self, audio: &[f32], prompt: &str, temperature: f32) -> Result<(String, bool), String> {
        use whisper_rs::{FullParams, SamplingStrategy};
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_n_threads(self.threads);
        p.set_language(if self.language == "auto" { None } else { Some(&self.language) });
        p.set_no_context(true); // same as condition_on_previous_text=False
        p.set_no_timestamps(true);
        p.set_single_segment(audio.len() < 30 * crate::audio::WHISPER_RATE as usize);
        p.set_suppress_blank(true);
        // No temperature fallback: whisper.cpp would otherwise decode up to 5 more times when a pass looks
        // shaky (a looping take with fallback took 15-17 s on 12/9). `transcribe` retries once, only when the
        // text actually loops.
        p.set_temperature(temperature);
        p.set_temperature_inc(if self.fallback { 0.2 } else { 0.0 });
        // Stop a pass as soon as it starts looping instead of letting it run to max_tokens.
        let stopped = std::sync::atomic::AtomicBool::new(false);
        unsafe {
            p.set_filter_logits_callback(Some(stop_loops));
            p.set_filter_logits_callback_user_data(&stopped as *const _ as *mut std::ffi::c_void);
        }
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        if !prompt.is_empty() {
            p.set_initial_prompt(prompt);
        }
        // whisper.cpp wants at least 1 s; pad short taps with silence.
        let min = crate::audio::WHISPER_RATE as usize + 1600;
        let padded;
        let audio = if audio.len() < min {
            padded = [audio, &vec![0.0; min - audio.len()]].concat();
            &padded[..]
        } else {
            audio
        };
        let secs = audio.len() as f32 / crate::audio::WHISPER_RATE as f32;
        // A runaway loop can't go on for long: nobody says more than ~12 tokens a second.
        p.set_max_tokens((secs * 12.0) as i32 + 32);
        if self.trim {
            // Same window as the Python app's chunk_length: the take + 2 s, at least 10 s (8 for Light), at most 30 s
            // (50 encoder frames per second; 1500 = the full window). Shorter windows made Whisper repeat itself.
            p.set_audio_ctx(((secs + 2.0).clamp(self.min_window, 30.0) * 50.0).ceil() as i32);
        }
        self.state.full(p, audio).map_err(|e| e.to_string())?;
        let mut text = String::new();
        for seg in self.state.as_iter() {
            if let Ok(s) = seg.to_str_lossy() {
                text.push_str(&s);
            }
        }
        Ok((text.trim().to_string(), stopped.load(std::sync::atomic::Ordering::Relaxed)))
    }
}

/// whisper.cpp calls this before picking each token. Once the tokens so far are looping
/// (`repeats::token_loop`), it leaves end-of-text as the only choice, so the pass ends right there, and flags
/// it in `user_data` (the pass's AtomicBool).
#[cfg(feature = "whisper")]
unsafe extern "C" fn stop_loops(
    ctx: *mut whisper_rs_sys::whisper_context,
    _state: *mut whisper_rs_sys::whisper_state,
    tokens: *const whisper_rs_sys::whisper_token_data,
    n_tokens: std::os::raw::c_int,
    logits: *mut f32,
    user_data: *mut std::ffi::c_void,
) {
    if ctx.is_null() || tokens.is_null() || logits.is_null() || n_tokens < 12 {
        return;
    }
    let ids: Vec<i32> = std::slice::from_raw_parts(tokens, n_tokens as usize).iter().map(|t| t.id).collect();
    if !crate::repeats::token_loop(&ids) {
        return;
    }
    let eot = whisper_rs_sys::whisper_token_eot(ctx);
    let n_vocab = whisper_rs_sys::whisper_n_vocab(ctx);
    if eot < 0 || eot >= n_vocab {
        return;
    }
    for (i, l) in std::slice::from_raw_parts_mut(logits, n_vocab as usize).iter_mut().enumerate() {
        if i as i32 != eot {
            *l = f32::NEG_INFINITY;
        }
    }
    if !user_data.is_null() {
        (*(user_data as *const std::sync::atomic::AtomicBool)).store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(feature = "whisper")]
pub struct Warmer {
    state: whisper_rs::WhisperState,
}

#[cfg(feature = "whisper")]
impl Warmer {
    /// A deliberately tiny pass (2 s window, 1 token, ~tens of ms): enough to keep the GPU clocked
    /// up without slowing the real transcription that follows when you let go.
    pub fn pulse(&mut self) {
        pulse_state(&mut self.state);
    }
}

#[cfg(feature = "whisper")]
impl Transcriber {
    /// The same tiny pass on this model's own working state, so the take that follows finds its
    /// buffers and the GPU both warm. No-op on CPU builds.
    pub fn pulse(&mut self) {
        if GPU_BUILD {
            pulse_state(&mut self.state);
        }
    }
}

#[cfg(feature = "whisper")]
fn pulse_state(state: &mut whisper_rs::WhisperState) {
    {
        use whisper_rs::{FullParams, SamplingStrategy};
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_n_threads(1);
        p.set_audio_ctx(100);
        p.set_max_tokens(1);
        p.set_single_segment(true);
        p.set_no_timestamps(true);
        p.set_no_context(true);
        p.set_temperature_inc(0.0);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        let _ = state.full(p, &[0.0; 17_600]);
    }
}

#[cfg(not(feature = "whisper"))]
pub struct Warmer;
#[cfg(not(feature = "whisper"))]
impl Warmer {
    pub fn pulse(&mut self) {}
}

#[cfg(not(feature = "whisper"))]
pub struct Transcriber {
    pub trim: bool,
}

#[cfg(not(feature = "whisper"))]
impl Transcriber {
    pub fn load(_: &Config, _: &std::path::Path) -> Result<Self, String> {
        Err("built without the `whisper` feature".into())
    }
    pub fn transcribe(&mut self, _: &[f32]) -> Result<String, String> {
        unreachable!()
    }
    pub fn time_short_take(&mut self, _: f32) -> f32 {
        0.0
    }
    pub fn warmer(&self) -> Option<Warmer> {
        None
    }

    pub fn pulse(&mut self) {}

    pub fn set_prompt(&mut self, _: &str, _: &str) {}

    pub fn transcribe_without_prompt(&mut self, _: &[f32]) -> Option<Result<String, String>> {
        None
    }
}

/// gpu_device -1 (auto): the first dedicated graphics card, else the first GPU of any kind. whisper.cpp's own
/// default is simply the first GPU, which on laptops with both is often the slow built-in one (Vulkan lists
/// Intel UHD before the NVIDIA card on the test laptop: 0.78 s vs 0.09 s for the same short take).
/// A graphics card worth using: a dedicated GPU (built-in graphics are often slower than the CPU for this,
/// so those run on the CPU like the Python app did on PCs without NVIDIA). Only in GPU builds.
#[cfg(feature = "whisper")]
pub fn has_dedicated_gpu() -> bool {
    use whisper_rs_sys as sys;
    GPU_BUILD
        && unsafe {
            (0..sys::ggml_backend_dev_count()).any(|i| {
                sys::ggml_backend_dev_type(sys::ggml_backend_dev_get(i))
                    == sys::ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_GPU
            })
        }
}
#[cfg(not(feature = "whisper"))]
pub fn has_dedicated_gpu() -> bool {
    false
}

#[cfg(feature = "whisper")]
fn pick_gpu() -> i32 {
    use whisper_rs_sys as sys;
    let mut gpus = 0;
    unsafe {
        for i in 0..sys::ggml_backend_dev_count() {
            match sys::ggml_backend_dev_type(sys::ggml_backend_dev_get(i)) {
                sys::ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_GPU => return gpus,
                sys::ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_IGPU => gpus += 1,
                _ => {}
            }
        }
    }
    0
}

/// `hint. <last 200 characters of context>` (either part may be empty).
#[allow(dead_code)] // unused in builds without whisper
pub fn prompt_text(hint: &str, context: &str) -> String {
    let context = context.trim();
    if context.is_empty() {
        return hint.to_string();
    }
    let skip = context.chars().count().saturating_sub(200);
    let tail: String = context.chars().skip(skip).collect();
    if hint.is_empty() {
        tail
    } else {
        format!("{hint}. {tail}")
    }
}

#[allow(dead_code)]
fn physical_cores() -> i32 {
    // Logical / 2 matches hyper-threaded laptops (the Python app's cpu_threads = physical cores).
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    threads_for(logical, hyper_threaded())
}

/// Small CPUs without hyper-threading (many tablets: 4 logical = 4 real cores) use all of them. Bigger ones
/// without it mix fast and slow cores, where half is the safer pick.
fn threads_for(logical: usize, hyper_threaded: bool) -> i32 {
    if !hyper_threaded && logical <= 4 {
        return logical.max(1) as i32;
    }
    (logical / 2).max(1) as i32
}

/// Whether any CPU core runs two threads. Assumed when Windows doesn't say.
fn hyper_threaded() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::SystemInformation::*;
        let mut cores: Vec<SYSTEM_LOGICAL_PROCESSOR_INFORMATION> = vec![std::mem::zeroed(); 1024];
        let mut bytes = std::mem::size_of_val(&cores[..]) as u32;
        if GetLogicalProcessorInformation(cores.as_mut_ptr(), &mut bytes) != 0 {
            cores.truncate(bytes as usize / std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>());
            return cores.iter().any(|c| c.Relationship == RelationProcessorCore && c.ProcessorMask.count_ones() > 1);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn small_cpus_without_hyper_threading_use_every_core() {
        assert_eq!(super::threads_for(4, true), 2); // Surface Pro 3
        assert_eq!(super::threads_for(4, false), 4);
        assert_eq!(super::threads_for(12, true), 6);
        assert_eq!(super::threads_for(8, false), 4);
    }

    #[test]
    fn prompt_joins_hint_and_recent_context() {
        assert_eq!(super::prompt_text("Kubernetes, Talk To Me", ""), "Kubernetes, Talk To Me");
        assert_eq!(super::prompt_text("", " so far "), "so far");
        assert_eq!(super::prompt_text("Words", "so far"), "Words. so far");
        let long = "é".repeat(250); // keeps whole characters
        assert_eq!(super::prompt_text("", &long).chars().count(), 200);
    }
}
