//! `TalkToMe.exe --bench <model.bin> <clip.wav>...` times transcription the way the app does it
//! (warm model, 6 runs per clip, first dropped) so it can be compared with the Python app.
//! Clips: 16-bit PCM WAV, mono, 16 kHz (what dev/ttm-bench/tts.ps1 writes).

use std::time::Instant;

fn read_wav(path: &str) -> Result<Vec<f32>, String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(format!("{path}: not a WAV file"));
    }
    let mut i = 12;
    let (mut fmt_ok, mut data) = (false, None);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            let ch = u16::from_le_bytes([body[2], body[3]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            let bits = u16::from_le_bytes([body[14], body[15]]);
            fmt_ok = ch == 1 && rate == 16_000 && bits == 16;
        } else if id == b"data" {
            data = Some(body);
        }
        i += 8 + len + (len & 1);
    }
    if !fmt_ok {
        return Err(format!("{path}: needs 16-bit mono 16 kHz"));
    }
    let data = data.ok_or(format!("{path}: no audio"))?;
    Ok(data.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect())
}

pub fn run(args: &[String]) -> i32 {
    let Some((model, clips)) = args.split_first() else {
        println!("usage: TalkToMe.exe --bench <model.bin> <clip.wav>...");
        return 2;
    };
    let mut cfg = crate::config::Config::default();
    if let Ok(d) = std::env::var("TTM_GPU_DEVICE") {
        cfg.gpu_device = d.parse().unwrap_or(0);
    }
    #[cfg(feature = "vulkan")]
    for d in whisper_rs::vulkan::list_devices() {
        println!("vulkan device {}: {} ({} MB)", d.id, d.name, d.vram.total / 1_048_576);
    }
    let t = Instant::now();
    let mut stt = match crate::stt::Transcriber::load(&cfg, std::path::Path::new(model)) {
        Ok(s) => s,
        Err(e) => {
            println!("{e}");
            return 1;
        }
    };
    let backend = if !crate::stt::GPU_BUILD {
        "cpu"
    } else if cfg!(feature = "cuda") {
        "cuda"
    } else {
        "vulkan"
    };
    println!("{model} [{backend}] loaded + warmed in {:.2} s", t.elapsed().as_secs_f32());
    #[cfg(feature = "whisper")]
    println!("{}", whisper_rs::print_system_info());
    // TTM_BENCH_IDLE=1 also times takes after the GPU has idled, like real use (with and without
    // the keep-awake pulses that run while the keys are held).
    let idle = std::env::var("TTM_BENCH_IDLE").is_ok();
    let mut warmer = if idle { stt.warmer() } else { None };
    for clip in clips {
        let audio = match read_wav(clip) {
            Ok(a) => a,
            Err(e) => {
                println!("{e}");
                continue;
            }
        };
        for trim in [true, false] {
            stt.trim = trim;
            let mut times = Vec::new();
            let mut text = String::new();
            for _ in 0..6 {
                let t = Instant::now();
                text = stt.transcribe(&audio).unwrap_or_else(|e| e);
                times.push(t.elapsed().as_secs_f64());
            }
            let mut rest = times[1..].to_vec();
            rest.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!(
                "{:5.1} s clip {}  median {:.3} s  min {:.3} s  | {}",
                audio.len() as f32 / 16_000.0,
                if trim { "trimmed" } else { "30 s   " },
                rest[rest.len() / 2],
                rest[0],
                text.chars().take(70).collect::<String>()
            );
            if trim {
                println!("        first run {:.3} s", times[0]);
            }
        }
        stt.trim = true;
        if idle {
            // gap None = no keep-awake; u64::MAX = same-state pulses, back to back.
            for gap in [None, Some(100u64), Some(0), Some(u64::MAX)] {
                let pulse = gap.is_some();
                if pulse && warmer.is_none() {
                    continue;
                }
                let same = gap == Some(u64::MAX);
                let mut times = Vec::new();
                for _ in 0..4 {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if let (true, Some(w)) = (pulse, warmer.as_mut()) {
                        let held = Instant::now();
                        while held.elapsed().as_millis() < 1500 {
                            if same {
                                stt.pulse();
                            } else {
                                w.pulse();
                                std::thread::sleep(std::time::Duration::from_millis(gap.unwrap_or(0)));
                            }
                        }
                    }
                    let t = Instant::now();
                    let _ = stt.transcribe(&audio);
                    times.push(t.elapsed().as_secs_f64());
                }
                times.sort_by(|a, b| a.partial_cmp(b).unwrap());
                println!(
                    "        after 3 s idle{}: median {:.3} s  min {:.3} s",
                    gap.map(|g| if g == u64::MAX {
                        " + 1.5 s keep-awake on the take's own state".to_string()
                    } else {
                        format!(" + 1.5 s keep-awake (gap {g} ms)")
                    })
                    .unwrap_or_default(),
                    times[times.len() / 2],
                    times[0]
                );
            }
        }
    }
    0
}
