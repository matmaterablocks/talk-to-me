//! Microphone capture. The stream stays open so a take starts instantly; while idle, a ring buffer
//! keeps the last second so each take can include `preroll_ms` of audio from before the key press.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub const WHISPER_RATE: u32 = 16_000;

struct Shared {
    recording: bool,
    take: Vec<f32>,
    ring: VecDeque<f32>,
}

pub struct Recorder {
    shared: Arc<Mutex<Shared>>,
    rate: u32,
    preroll: usize,
    _stream: cpal::Stream,
}

impl Recorder {
    pub fn open(preroll_ms: u32) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or("no microphone found")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let rate = supported.sample_rate();
        let channels = supported.channels() as usize;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let ring_len = rate as usize; // 1 s
        let shared = Arc::new(Mutex::new(Shared {
            recording: false,
            take: Vec::with_capacity(rate as usize * 30),
            ring: VecDeque::with_capacity(ring_len),
        }));

        let push = {
            let shared = shared.clone();
            move |mono: &mut dyn Iterator<Item = f32>| {
                let mut s = shared.lock().unwrap();
                if s.recording {
                    s.take.extend(mono);
                } else {
                    for x in mono {
                        if s.ring.len() == ring_len {
                            s.ring.pop_front();
                        }
                        s.ring.push_back(x);
                    }
                }
            }
        };
        let err = |e| eprintln!("mic error: {e}");

        let stream = match format {
            cpal::SampleFormat::F32 => {
                let push = push.clone();
                device.build_input_stream(
                    config,
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        push(&mut data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32))
                    },
                    err,
                    None,
                )
            }
            cpal::SampleFormat::I16 => device.build_input_stream(
                config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    push(
                        &mut data
                            .chunks(channels)
                            .map(|f| f.iter().map(|&v| v as f32 / 32768.0).sum::<f32>() / channels as f32),
                    )
                },
                err,
                None,
            ),
            other => return Err(format!("unsupported mic sample format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;

        let preroll = (rate as usize * preroll_ms as usize / 1000).min(ring_len);
        Ok(Self { shared, rate, preroll, _stream: stream })
    }

    pub fn start(&self) {
        let mut s = self.shared.lock().unwrap();
        let skip = s.ring.len().saturating_sub(self.preroll);
        let pre: Vec<f32> = s.ring.iter().skip(skip).copied().collect();
        s.take.clear();
        s.take.extend(pre);
        s.recording = true;
    }

    /// True when the end of the take so far is as quiet as this take's pauses: you'd finished talking
    /// before letting go, so the release tail can be skipped (port of the Python app's quiet_at_release).
    pub fn quiet_now(&self) -> bool {
        let tail: Vec<f32> = {
            let s = self.shared.lock().unwrap();
            let keep = (self.rate as usize * 20).min(s.take.len());
            s.take[s.take.len() - keep..].to_vec()
        };
        quiet_at_end(&tail, self.rate)
    }

    /// Ends the take and returns it as 16 kHz mono, ready for whisper.cpp.
    pub fn stop(&self) -> Vec<f32> {
        let take = {
            let mut s = self.shared.lock().unwrap();
            s.recording = false;
            std::mem::take(&mut s.take)
        };
        resample(&take, self.rate, WHISPER_RATE)
    }
}

fn quiet_at_end(audio: &[f32], rate: u32) -> bool {
    let block = (rate as usize * 30 / 1000).max(1);
    let n = audio.len() / block;
    if n < 12 {
        return false; // too short to tell: keep the tail
    }
    let start = audio.len() - n * block;
    let rms: Vec<f32> = audio[start..]
        .chunks_exact(block)
        .map(|b| (b.iter().map(|x| x * x).sum::<f32>() / block as f32).sqrt())
        .collect();
    let mut sorted = rms.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f32| sorted[((sorted.len() - 1) as f32 * p).round() as usize];
    let (floor, loud) = (pct(0.10), pct(0.90));
    if loud < 4.0 * floor {
        return false; // no clear speech vs silence (noisy room, whisper): keep the tail
    }
    let threshold = (3.0 * floor).max(floor + 0.12 * (loud - floor));
    rms[rms.len() - 3..].iter().all(|&r| r < threshold)
}

/// Linear resampler. Good enough for speech into Whisper; swap for a windowed-sinc one if accuracy suffers.
fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio) as usize;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * ratio;
            let j = pos as usize;
            let frac = (pos - j as f64) as f32;
            let a = input[j];
            let b = *input.get(j + 1).unwrap_or(&a);
            a + (b - a) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn quiet_end_detected() {
        let rate = 16_000;
        let mut a: Vec<f32> = (0..rate).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect(); // speech-ish
        a.extend(vec![0.001f32; rate as usize / 2]); // then silence
        assert!(super::quiet_at_end(&a, rate));
        let b: Vec<f32> = (0..rate * 2).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect();
        assert!(!super::quiet_at_end(&b, rate)); // still talking at release
    }

    #[test]
    fn resample_48k_to_16k_keeps_duration() {
        let one_second = vec![0.0f32; 48_000];
        assert_eq!(super::resample(&one_second, 48_000, 16_000).len(), 16_000);
    }
}
