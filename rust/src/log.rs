//! talktome-rs.log next to config.json: one line per take with timings only, plus start-up and error
//! lines; never your words.
//! Capped at ~1 MB (starts over).

use std::io::Write;

fn append(line: &str) {
    let path = crate::config::app_dir().join("talktome-rs.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{secs} {line}");
    }
}

/// Start-up and error lines (never dictated text). Also printed to the console in debug builds.
pub fn note(msg: &str) {
    eprintln!("{msg}");
    append(msg);
}

/// `early_parts`: long takes, passes done while you were still talking (`stt_s` is only the last one).
/// `total_s`: from letting go to Ctrl+V being sent (since 12/8; earlier logs also counted the 0.25 s clipboard wait).
/// `words`: how many words were pasted (a count only), so a take cut short (few words for a long take) shows up.
/// `peak`/`rms`: how loud the take was (0-1), to tell a silent or noise-only take from a cut-off transcription.
#[allow(clippy::too_many_arguments)]
pub fn take(
    audio_s: f32,
    early_parts: usize,
    model: &str,
    skipped_tail: bool,
    stt_s: f32,
    total_s: f32,
    words: usize,
    peak: f32,
    rms: f32,
) {
    append(&format!(
        "take {audio_s:.1}s {model:8} tail {} transcribe {stt_s:.2}s release->pasted {total_s:.2}s words {words} level {peak:.2}/{rms:.3}{}",
        if skipped_tail { "skipped" } else { "kept   " },
        if early_parts > 0 { format!(" early parts {early_parts}") } else { String::new() }
    ));
}
