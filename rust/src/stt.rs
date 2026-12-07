//! Speech to text with whisper.cpp (whisper-rs). The model is loaded once and warmed up at start,
//! so the first take is as fast as the rest.

use crate::config::Config;

#[cfg(feature = "whisper")]
pub struct Transcriber {
    state: whisper_rs::WhisperState,
    threads: i32,
    language: String,
    prompt: String,
}

#[cfg(feature = "whisper")]
impl Transcriber {
    pub fn load(cfg: &Config) -> Result<Self, String> {
        use whisper_rs::{WhisperContext, WhisperContextParameters};
        whisper_rs::install_logging_hooks(); // keep whisper.cpp's chatter out of the console
        let mut params = WhisperContextParameters::default();
        params.use_gpu(cfg.use_gpu && cfg!(feature = "cuda"));
        params.flash_attn = cfg.use_gpu && cfg!(feature = "cuda");
        let ctx = WhisperContext::new_with_params(&cfg.model, params)
            .map_err(|e| format!("couldn't load model {}: {e}", cfg.model.display()))?;
        let state = ctx.create_state().map_err(|e| e.to_string())?;
        let threads = if cfg.threads > 0 { cfg.threads as i32 } else { physical_cores() };
        let mut t = Self { state, threads, language: cfg.language.clone(), prompt: cfg.initial_prompt.clone() };
        let _ = t.transcribe(&vec![0.0; crate::audio::WHISPER_RATE as usize]); // warm-up
        Ok(t)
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

#[cfg(not(feature = "whisper"))]
pub struct Transcriber;

#[cfg(not(feature = "whisper"))]
impl Transcriber {
    pub fn load(_: &Config) -> Result<Self, String> {
        Err("built without the `whisper` feature".into())
    }
    pub fn transcribe(&mut self, _: &[f32]) -> Result<String, String> {
        unreachable!()
    }
}

#[allow(dead_code)]
fn physical_cores() -> i32 {
    // Logical / 2 matches hyper-threaded laptops (the Python app's cpu_threads = physical cores).
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (logical / 2).max(1) as i32
}
