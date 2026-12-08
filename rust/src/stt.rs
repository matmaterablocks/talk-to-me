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
            fallback: false,
            language: cfg.language.clone(),
            base_prompt: cfg.initial_prompt.clone(),
            prompt: cfg.initial_prompt.clone(),
        };
        let _ = t.transcribe(&vec![0.0; crate::audio::WHISPER_RATE as usize]); // warm-up
        Ok(t)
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

    pub fn transcribe(&mut self, audio: &[f32]) -> Result<String, String> {
        use whisper_rs::{FullParams, SamplingStrategy};
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_n_threads(self.threads);
        p.set_language(if self.language == "auto" { None } else { Some(&self.language) });
        p.set_no_context(true); // same as condition_on_previous_text=False
        p.set_no_timestamps(true);
        p.set_single_segment(audio.len() < 30 * crate::audio::WHISPER_RATE as usize);
        p.set_suppress_blank(true);
        // No temperature fallback: when a pass looks shaky, whisper.cpp would otherwise decode
        // up to 5 more times (seconds on a slow GPU). One greedy pass, like a quick dictation wants.
        p.set_temperature(0.0);
        p.set_temperature_inc(if self.fallback { 0.2 } else { 0.0 });
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        if !self.prompt.is_empty() {
            p.set_initial_prompt(&self.prompt);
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
        if self.trim {
            // Same window as the Python app's chunk_length: the take + 2 s, at least 10 s, at most 30 s
            // (50 encoder frames per second; 1500 = the full window). Shorter windows made Whisper repeat itself.
            let secs = audio.len() as f32 / crate::audio::WHISPER_RATE as f32;
            p.set_audio_ctx(((secs + 2.0).clamp(10.0, 30.0) * 50.0).ceil() as i32);
        }
        self.state.full(p, audio).map_err(|e| e.to_string())?;
        let mut text = String::new();
        for seg in self.state.as_iter() {
            if let Ok(s) = seg.to_str_lossy() {
                text.push_str(&s);
            }
        }
        Ok(text.trim().to_string())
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
    pub fn warmer(&self) -> Option<Warmer> {
        None
    }

    pub fn pulse(&mut self) {}

    pub fn set_prompt(&mut self, _: &str, _: &str) {}
}

/// gpu_device -1 (auto): the first dedicated graphics card, else the first GPU of any kind. whisper.cpp's own
/// default is simply the first GPU, which on laptops with both is often the slow built-in one (Vulkan lists
/// Intel UHD before the NVIDIA card on the test laptop: 0.78 s vs 0.09 s for the same short take).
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
    (logical / 2).max(1) as i32
}

#[cfg(test)]
mod tests {
    #[test]
    fn prompt_joins_hint_and_recent_context() {
        assert_eq!(super::prompt_text("Kubernetes, Talk To Me", ""), "Kubernetes, Talk To Me");
        assert_eq!(super::prompt_text("", " so far "), "so far");
        assert_eq!(super::prompt_text("Words", "so far"), "Words. so far");
        let long = "é".repeat(250); // keeps whole characters
        assert_eq!(super::prompt_text("", &long).chars().count(), 200);
    }
}
