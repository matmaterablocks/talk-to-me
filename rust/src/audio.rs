//! Microphone capture. The stream stays open so a take starts instantly; while idle, a ring buffer
//! keeps the last second so each take can include `preroll_ms` of audio from before the key press.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const WHISPER_RATE: u32 = 16_000;

/// No audio from the mic for this long means its stream has stalled (Windows delivers every ~10 ms).
const STALLED_AFTER: Duration = Duration::from_secs(2);
/// A mic that keeps failing is retried at most this often.
const RETRY_EVERY: Duration = Duration::from_secs(10);

struct Shared {
    recording: bool,
    take: Vec<f32>,
    ring: VecDeque<f32>,
}

/// Written by the mic's own thread, read by the worker: is the stream still alive?
#[derive(Default)]
struct Health {
    /// Milliseconds since `Recorder::epoch` when audio last arrived.
    last_data_ms: AtomicU64,
    /// The stream reported it's finished (mic unplugged, Windows switched the default mic, audio service
    /// restarted, sleep). cpal never reopens it by itself: the app used to go deaf until it was restarted.
    broken: AtomicBool,
    /// Audio glitches (dropped buffers) since the last time they were logged.
    glitches: AtomicU32,
    /// Which stream is current: bumped on every reopen.
    generation: AtomicU32,
}

pub struct Recorder {
    shared: Arc<Mutex<Shared>>,
    health: Arc<Health>,
    epoch: Instant,
    rate: Cell<u32>,
    preroll_ms: u32,
    stream: RefCell<Option<cpal::Stream>>,
    opened_at: Cell<Instant>,
    last_try: Cell<Option<Instant>>,
    last_glitch_note: Cell<Instant>,
    /// The last reopen failed (logged once per streak).
    failing: Cell<bool>,
    /// How many times the mic was reopened (for the hourly health line).
    pub reopens: Cell<u32>,
}

impl Recorder {
    pub fn open(preroll_ms: u32) -> Result<Self, String> {
        let now = Instant::now();
        let r = Self {
            shared: Arc::new(Mutex::new(Shared { recording: false, take: Vec::new(), ring: VecDeque::new() })),
            health: Arc::new(Health::default()),
            epoch: now,
            rate: Cell::new(WHISPER_RATE),
            preroll_ms,
            stream: RefCell::new(None),
            opened_at: Cell::new(now),
            last_try: Cell::new(None),
            last_glitch_note: Cell::new(now),
            failing: Cell::new(false),
            reopens: Cell::new(0),
        };
        r.connect()?;
        Ok(r)
    }

    fn preroll(&self) -> usize {
        let rate = self.rate.get() as usize;
        (rate * self.preroll_ms as usize / 1000).min(rate)
    }

    /// Opens a stream on Windows' current default mic (dropping the old one first).
    fn connect(&self) -> Result<(), String> {
        // The old stream (if any) is stopped on a helper thread: a stream stuck inside the audio driver must
        // not hold up the app, and its late audio, if any, is ignored (`generation`).
        let gen = self.health.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old) = self.stream.borrow_mut().take() {
            let _ = std::thread::Builder::new().name("old mic".into()).spawn(move || drop(old));
        }
        self.last_try.set(Some(Instant::now()));
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or("no microphone found")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let rate = supported.sample_rate();
        let channels = supported.channels() as usize;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let ring_len = rate as usize; // 1 s
        {
            let mut s = self.shared.lock().unwrap();
            s.ring = VecDeque::with_capacity(ring_len); // audio from the old mic is stale
            if s.take.capacity() == 0 {
                s.take.reserve(rate as usize * 30);
            }
        }
        self.health.broken.store(false, Ordering::Relaxed);
        self.health.last_data_ms.store(self.epoch.elapsed().as_millis() as u64, Ordering::Relaxed);

        let push = {
            let shared = self.shared.clone();
            let health = self.health.clone();
            let epoch = self.epoch;
            let mut boosted = false;
            move |mono: &mut dyn Iterator<Item = f32>| {
                if health.generation.load(Ordering::Relaxed) != gen {
                    return; // replaced by a newer stream
                }
                if !boosted {
                    boosted = true;
                    boost_this_thread();
                }
                health.last_data_ms.store(epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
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
        let err = {
            let health = self.health.clone();
            move |e: cpal::Error| match e.kind() {
                _ if health.generation.load(Ordering::Relaxed) != gen => {} // an old stream winding down
                // A dropped buffer: the stream carries on. Counted, logged now and then (it used to fill the log).
                cpal::ErrorKind::Xrun => {
                    health.glitches.fetch_add(1, Ordering::Relaxed);
                }
                // Rerouted by the OS and still running.
                cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied => {}
                _ => {
                    crate::log::note(&format!("mic stream ended: {e}"));
                    health.broken.store(true, Ordering::Relaxed);
                }
            }
        };

        let stream = match format {
            cpal::SampleFormat::F32 => {
                let mut push = push;
                device.build_input_stream(
                    config,
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        push(&mut data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32))
                    },
                    err,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let mut push = push;
                device.build_input_stream(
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
                )
            }
            other => return Err(format!("unsupported mic sample format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        self.rate.set(rate);
        self.opened_at.set(Instant::now());
        *self.stream.borrow_mut() = Some(stream);
        Ok(())
    }

    /// Why the mic needs reopening, if it does: its stream ended or stopped delivering audio.
    fn trouble(&self) -> Option<&'static str> {
        if self.stream.borrow().is_none() {
            return Some("no mic stream");
        }
        if self.health.broken.load(Ordering::Relaxed) {
            return Some("stream ended");
        }
        let now_ms = self.epoch.elapsed().as_millis() as u64;
        let quiet_ms = now_ms.saturating_sub(self.health.last_data_ms.load(Ordering::Relaxed));
        if quiet_ms > STALLED_AFTER.as_millis() as u64 && self.opened_at.get().elapsed() > STALLED_AFTER {
            return Some("no audio arriving");
        }
        None
    }

    /// Checks the mic is still alive and reopens it on Windows' current default mic if not (after sleep, a
    /// headset coming or going, or the audio service restarting). Call while idle every couple of seconds,
    /// and at the start of each take. Costs two atomic reads when all is well. `force`: reopen anyway, and why
    /// (the PC just woke up, a take came out garbled, a long idle stretch). True when the mic is live afterwards.
    pub fn keep_alive(&self, force: Option<&'static str>) -> bool {
        if self.shared.lock().unwrap().recording {
            return true; // never mid-take
        }
        let glitches = self.health.glitches.load(Ordering::Relaxed);
        if glitches > 0 && self.last_glitch_note.get().elapsed() >= Duration::from_secs(600) {
            self.health.glitches.store(0, Ordering::Relaxed);
            self.last_glitch_note.set(Instant::now());
            crate::log::note(&format!("mic: {glitches} audio glitches (dropped buffers) since the last note"));
        }
        let why = match (force, self.trouble()) {
            (_, Some(why)) => why,
            (Some(why), None) => why,
            (None, None) => return true,
        };
        if force.is_none() && self.last_try.get().is_some_and(|t| t.elapsed() < RETRY_EVERY) {
            return self.stream.borrow().is_some(); // tried a moment ago; don't hammer it
        }
        let t = Instant::now();
        match self.connect() {
            Ok(()) => {
                self.failing.set(false);
                self.reopens.set(self.reopens.get() + 1);
                crate::log::note(&format!(
                    "mic reopened ({why}) in {:.2} s at {} Hz",
                    t.elapsed().as_secs_f32(),
                    self.rate.get()
                ));
                true
            }
            Err(e) => {
                if !self.failing.replace(true) {
                    crate::log::note(&format!("mic couldn't reopen ({why}): {e}; retrying every 10 s"));
                }
                false
            }
        }
    }

    /// How long ago the mic stream was (re)opened.
    pub fn opened_ago(&self) -> Duration {
        self.opened_at.get().elapsed()
    }

    /// Starts a take. False when there's no working mic (it was checked, and reopened if it had died).
    pub fn start(&self) -> bool {
        let live = self.keep_alive(None);
        let preroll = self.preroll();
        let mut s = self.shared.lock().unwrap();
        let skip = s.ring.len().saturating_sub(preroll);
        let pre: Vec<f32> = s.ring.iter().skip(skip).copied().collect();
        s.take.clear();
        s.take.extend(pre);
        s.recording = true;
        live
    }

    /// True when the end of the take so far is as quiet as this take's pauses: you'd finished talking
    /// before letting go, so the release tail can be skipped (port of the Python app's quiet_at_release).
    pub fn quiet_now(&self) -> bool {
        let tail: Vec<f32> = {
            let s = self.shared.lock().unwrap();
            let keep = (self.rate.get() as usize * 20).min(s.take.len());
            s.take[s.take.len() - keep..].to_vec()
        };
        quiet_at_end(&tail, self.rate.get())
    }

    /// Ends the take and returns it as 16 kHz mono, ready for whisper.cpp.
    pub fn stop(&self) -> Vec<f32> {
        self.stop_from(0).0
    }

    /// Ends the take; returns the audio from `from` (a position from `next_cut`) on, as 16 kHz mono,
    /// and the whole take's length in 16 kHz samples.
    pub fn stop_from(&self, from: usize) -> (Vec<f32>, usize) {
        let take = {
            let mut s = self.shared.lock().unwrap();
            s.recording = false;
            std::mem::take(&mut s.take)
        };
        let total = (take.len() as u64 * WHISPER_RATE as u64 / self.rate.get() as u64) as usize;
        (resample(&take[from.min(take.len())..], self.rate.get(), WHISPER_RATE), total)
    }

    /// Long takes: where to cut off the audio not yet sent (from `start` on) for a pass while you keep
    /// talking. None until `cuts.wait` s are waiting; then the quietest 300 ms after the first `cuts.after` s, if
    /// it's a pause, or wherever it is once `cuts.force` s are waiting. Port of the Python app's _streamer.
    pub fn next_cut(&self, start: usize, cuts: &Cuts) -> Option<usize> {
        let s = self.shared.lock().unwrap();
        if !s.recording {
            return None;
        }
        find_cut(&s.take[start.min(s.take.len())..], self.rate.get(), cuts).map(|cut| start + cut)
    }

    /// The last `max_secs` of the take, not earlier than `from`, as 16 kHz mono (live preview).
    pub fn recent(&self, from: usize, max_secs: f32) -> Vec<f32> {
        let part: Vec<f32> = {
            let s = self.shared.lock().unwrap();
            let start = s.take.len().saturating_sub((max_secs * self.rate.get() as f32) as usize).max(from);
            s.take[start.min(s.take.len())..].to_vec()
        };
        resample(&part, self.rate.get(), WHISPER_RATE)
    }

    /// Audio between two positions from `next_cut`, as 16 kHz mono.
    pub fn segment(&self, from: usize, to: usize) -> Vec<f32> {
        let part: Vec<f32> = {
            let s = self.shared.lock().unwrap();
            let to = to.min(s.take.len());
            s.take[from.min(to)..to].to_vec()
        };
        resample(&part, self.rate.get(), WHISPER_RATE)
    }
}

/// The last take's audio (16 kHz mono), kept in memory only, so Save my last recording can write it out
/// when you ask. Replaced by each take; never written anywhere on its own.
pub static LAST_TAKE: Mutex<Vec<f32>> = Mutex::new(Vec::new());

/// Writes the last take as a 16-bit 16 kHz mono WAV. False if there's no take yet.
pub fn save_last_take(path: &std::path::Path) -> std::io::Result<bool> {
    use std::io::Write;
    let audio = LAST_TAKE.lock().unwrap().clone();
    if audio.is_empty() {
        return Ok(false);
    }
    let data_len = (audio.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&WHISPER_RATE.to_le_bytes());
    out.extend_from_slice(&(WHISPER_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for x in audio {
        out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::File::create(path)?.write_all(&out)?;
    Ok(true)
}

/// (peak, RMS) of a take: for the log, so a take that was silent or only noise shows up as such.
pub fn levels(audio: &[f32]) -> (f32, f32) {
    if audio.is_empty() {
        return (0.0, 0.0);
    }
    let peak = audio.iter().fold(0f32, |m, x| m.max(x.abs()));
    let rms = (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).sqrt();
    (peak, rms)
}

/// The mic's thread hands each buffer over in microseconds, but at normal priority a busy CPU (a long
/// transcription, a build) can keep it waiting long enough for Windows to drop audio. Same as what cpal's
/// optional "realtime" feature does.
fn boost_this_thread() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
}

/// When a long take is cut into pieces, in seconds (see `Recorder::next_cut`).
pub struct Cuts {
    pub wait: usize,
    pub after: usize,
    pub force: usize,
}

pub const CUTS: Cuts = Cuts { wait: 20, after: 15, force: 27 };

/// On a slow CPU a pass over 15-20 s costs seconds, so cut sooner: less is left to do when you let go.
pub const CUTS_SLOW_CPU: Cuts = Cuts { wait: 10, after: 7, force: 16 };

/// See `Recorder::next_cut`. Returns an offset into `pending`.
fn find_cut(pending: &[f32], rate: u32, cuts: &Cuts) -> Option<usize> {
    let rate = rate as usize;
    if pending.len() < cuts.wait * rate {
        return None;
    }
    let frame = (rate / 20).max(1); // 50 ms
    let rms: Vec<f32> =
        pending.chunks_exact(frame).map(|b| (b.iter().map(|x| x * x).sum::<f32>() / frame as f32).sqrt()).collect();
    if rms.len() < 6 {
        return None;
    }
    let win: Vec<f32> = rms.windows(6).map(|w| w.iter().sum::<f32>() / 6.0).collect(); // 300 ms
    let (lo, hi) = (cuts.after * 20, win.len().saturating_sub(4));
    if hi <= lo {
        return None;
    }
    let i = (lo..hi).min_by(|&a, &b| win[a].total_cmp(&win[b])).unwrap_or(lo); // first quietest
    let mut sorted = rms.clone();
    sorted.sort_by(f32::total_cmp);
    let median = if sorted.len() % 2 == 1 {
        sorted[sorted.len() / 2]
    } else {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0
    };
    if win[i] > 0.5 * median && pending.len() < cuts.force * rate {
        return None; // no pause yet: wait for one (forced cut at `cuts.force`)
    }
    Some((i + 3) * frame)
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
    fn cuts_long_takes_at_a_pause() {
        let rate = 16_000u32;
        let r = rate as usize;
        let talk = |n: usize| -> Vec<f32> { (0..n).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect() };
        // 19 s: too early to cut.
        assert_eq!(super::find_cut(&talk(19 * r), rate, &super::CUTS), None);
        // 18 s talk, 0.5 s pause, 3 s talk: cut inside the pause.
        let mut a = talk(18 * r);
        a.extend(vec![0.0f32; r / 2]);
        a.extend(talk(3 * r));
        let cut = super::find_cut(&a, rate, &super::CUTS).expect("cut");
        assert!(cut >= 18 * r && cut <= 18 * r + r / 2, "cut at {cut}");
        // 22 s with no pause: wait; 27 s: forced cut.
        assert_eq!(super::find_cut(&talk(22 * r), rate, &super::CUTS), None);
        assert!(super::find_cut(&talk(27 * r), rate, &super::CUTS).is_some());
        // On a slow CPU sooner: 8 s talk, a pause, 2 s talk.
        let mut b = talk(8 * r);
        b.extend(vec![0.0f32; r / 2]);
        b.extend(talk(2 * r));
        let cut = super::find_cut(&b, rate, &super::CUTS_SLOW_CPU).expect("early cut");
        assert!(cut >= 8 * r && cut <= 8 * r + r / 2, "cut at {cut}");
    }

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
    fn saves_a_wav() {
        *super::LAST_TAKE.lock().unwrap() = vec![0.5f32; 1600];
        let path = std::env::temp_dir().join("ttm-test-take.wav");
        assert!(super::save_last_take(&path).unwrap());
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 44 + 3200);
        assert_eq!(&bytes[..4], b"RIFF");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn resample_48k_to_16k_keeps_duration() {
        let one_second = vec![0.0f32; 48_000];
        assert_eq!(super::resample(&one_second, 48_000, 16_000).len(), 16_000);
    }
}
