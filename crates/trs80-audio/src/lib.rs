//! Live audio output, over cpal.
//!
//! This crate exists so that no platform audio library is linked into `trs80-host`.
//! The host defines the [`AudioSink`] trait and the resampling; everything
//! CoreAudio/WASAPI/ALSA-shaped is confined here, which keeps
//! `cargo test --workspace` runnable on a machine with no sound card.
//!
//! # Why a thread owns the stream
//!
//! `cpal::Stream` is not `Send` on every backend, and the sink has to live on the
//! emulator thread inside `Ctx`. So a dedicated thread creates the stream and parks;
//! the two sides share only a ring buffer behind an `Arc`, which is `Send` on every
//! platform.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use trs80_host::AudioSink;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Ring capacity in milliseconds: 200, which the stream's rate turns into frames. Long enough to ride out a
/// scheduling hiccup, short enough that keystrokes do not feel delayed.
const CAPACITY_MS: usize = 200;

/// Why sound could not start.
///
/// The causes are kept as text, on purpose: cpal's errors differ by stage and by backend, and
/// what a person or a log needs from them is what they say.
#[derive(Debug)]
pub enum AudioError {
    NoDevice,
    /// The device would not say what output it takes.
    Config(String),
    /// The device takes only samples of a format this cannot write.
    Format(String),
    /// The stream would not be built, or would not play.
    Build(String),
    /// The audio thread would not start, or ended before it said whether the stream played.
    Thread(String),
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioError::NoDevice => write!(f, "no audio output device"),
            AudioError::Config(e) => {
                write!(
                    f,
                    "could not read the audio device's output configuration: {e}"
                )
            }
            AudioError::Format(format) => write!(
                f,
                "the audio device takes {format} samples, which this cannot write"
            ),
            AudioError::Build(e) => write!(f, "could not open the audio device: {e}"),
            AudioError::Thread(e) => write!(f, "the audio thread did not start: {e}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// The buffer shared between the emulator thread and the device callback.
struct Ring {
    frames: Mutex<VecDeque<f32>>,
    capacity: usize,
    /// Held so the callback can fade rather than click when it runs dry.
    last: Mutex<f32>,
}

impl Ring {
    fn new(capacity: usize) -> Ring {
        Ring {
            frames: Mutex::new(VecDeque::with_capacity(capacity)),
            capacity,
            last: Mutex::new(0.0),
        }
    }

    fn queued(&self) -> usize {
        self.frames.lock().map(|q| q.len()).unwrap_or(0)
    }

    fn push(&self, frames: &[f32]) {
        if let Ok(mut q) = self.frames.lock() {
            let room = self.capacity.saturating_sub(q.len());
            q.extend(frames.iter().copied().take(room));
        }
    }

    /// Fill a device buffer, fading toward silence on underrun.
    ///
    /// Repeating the last frame decayed is deliberate: writing raw zeros in the
    /// middle of a waveform *is* the click people complain about.
    fn fill(&self, out: &mut [f32], channels: usize) {
        let mut q = match self.frames.lock() {
            Ok(q) => q,
            Err(_) => {
                out.fill(0.0);
                return;
            }
        };
        let mut last = self.last.lock().map(|g| *g).unwrap_or(0.0);
        for frame in out.chunks_mut(channels.max(1)) {
            let v = match q.pop_front() {
                Some(v) => {
                    last = v;
                    v
                }
                None => {
                    last *= 0.99;
                    last
                }
            };
            frame.fill(v);
        }
        if let Ok(mut g) = self.last.lock() {
            *g = last;
        }
    }
}

/// Stream errors, each said once. cpal calls back for every one, and a device that went away
/// printed the same line, prefixed `trs80-audio:`, many times a second. The last is kept for
/// the host to read.
#[derive(Default)]
struct StreamErrors {
    seen: Mutex<Vec<String>>,
}

impl StreamErrors {
    /// The line to print for `e`, the first time it is seen; `None` after that.
    fn first(&self, e: &str) -> Option<String> {
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        if seen.iter().any(|s| s == e) {
            return None;
        }
        seen.push(e.to_string());
        Some(format!("trs80: audio stream: {e}"))
    }

    /// The last error seen, if any.
    fn last(&self) -> Option<String> {
        let seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        seen.last().cloned()
    }
}

/// A handle the emulator thread holds. Dropping it stops the stream.
pub struct CpalSink {
    ring: Arc<Ring>,
    rate: u32,
    stop: Arc<(Mutex<bool>, Condvar)>,
    alive: Arc<AtomicBool>,
    errors: Arc<StreamErrors>,
}

impl AudioSink for CpalSink {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn queued(&self) -> usize {
        self.ring.queued()
    }
    fn free(&self) -> usize {
        self.ring.capacity.saturating_sub(self.ring.queued())
    }
    fn push(&mut self, frames: &[f32]) {
        if self.alive.load(Ordering::Relaxed) {
            self.ring.push(frames);
        }
    }
    fn trouble(&self) -> Option<String> {
        self.errors.last()
    }
}

impl Drop for CpalSink {
    fn drop(&mut self) {
        let (lock, cv) = &*self.stop;
        if let Ok(mut stop) = lock.lock() {
            *stop = true;
        }
        cv.notify_all();
    }
}

/// Open the default output device.
///
/// Returns an error rather than panicking when there is no sound card, so a headless
/// or CI run simply has no audio.
pub fn open() -> Result<Box<dyn AudioSink>, AudioError> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(AudioError::NoDevice)?;
    let default = device
        .default_output_config()
        .map_err(|e| AudioError::Config(e.to_string()))?;
    // Float at the default rate where the device offers it, since that is what the emulator
    // makes; otherwise the default, whatever its format, converted on the way out.
    let supported = device
        .supported_output_configs()
        .ok()
        .and_then(|mut all| {
            all.find(|c| {
                c.sample_format() == cpal::SampleFormat::F32
                    && c.channels() == default.channels()
                    && (c.min_sample_rate()..=c.max_sample_rate()).contains(&default.sample_rate())
            })
        })
        .map(|c| c.with_sample_rate(default.sample_rate()))
        .unwrap_or(default);
    let rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let ring = Arc::new(Ring::new(rate as usize * CAPACITY_MS / 1000));
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let alive = Arc::new(AtomicBool::new(true));
    let errors = Arc::new(StreamErrors::default());

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), AudioError>>();
    {
        let ring = Arc::clone(&ring);
        let stop = Arc::clone(&stop);
        let alive = Arc::clone(&alive);
        let errors = Arc::clone(&errors);
        std::thread::Builder::new()
            .name("trs80-audio".into())
            .spawn(move || {
                let said = Said {
                    errors: &errors,
                    alive: &alive,
                };
                let build = match format {
                    cpal::SampleFormat::F32 => {
                        stream::<f32>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::F64 => {
                        stream::<f64>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::I8 => {
                        stream::<i8>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::I16 => {
                        stream::<i16>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::I32 => {
                        stream::<i32>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::I64 => {
                        stream::<i64>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::U8 => {
                        stream::<u8>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::U16 => {
                        stream::<u16>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::U32 => {
                        stream::<u32>(&device, &config, &ring, channels, &said)
                    }
                    cpal::SampleFormat::U64 => {
                        stream::<u64>(&device, &config, &ring, channels, &said)
                    }
                    other => {
                        alive.store(false, Ordering::Relaxed);
                        let _ = ready_tx.send(Err(AudioError::Format(format!("{other:?}"))));
                        return;
                    }
                };

                let stream = match build.and_then(|s| {
                    s.play()
                        .map(|_| s)
                        .map_err(|e| cpal::BuildStreamError::BackendSpecific {
                            err: cpal::BackendSpecificError {
                                description: e.to_string(),
                            },
                        })
                }) {
                    Ok(s) => s,
                    Err(e) => {
                        alive.store(false, Ordering::Relaxed);
                        let _ = ready_tx.send(Err(AudioError::Build(e.to_string())));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));

                // Park until the sink is dropped; `stream` must outlive the callback.
                let (lock, cv) = &*stop;
                let mut done = lock.lock().unwrap();
                while !*done {
                    done = cv.wait(done).unwrap();
                }
                drop(stream);
                alive.store(false, Ordering::Relaxed);
            })
            .map_err(|e| AudioError::Thread(e.to_string()))?;
    }

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Box::new(CpalSink {
            ring,
            rate,
            stop,
            alive,
            errors,
        })),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(AudioError::Thread(
            "it ended before saying whether the sound played".into(),
        )),
    }
}

/// A stream of samples of type `T`, filled from `ring`. Every format goes through the one
/// float fill and is converted on the way out, so a device whose default is 32-bit integer,
/// 8-bit or 64-bit float plays as one whose default is float does. Only F32, I16 and U16
/// were built before, and anything else ran silent with "unsupported sample format".
fn stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    ring: &Arc<Ring>,
    channels: usize,
    said: &Said,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let ring = Arc::clone(ring);
    // Kept from one callback to the next, so a steady stream allocates only at its start.
    let mut floats: Vec<f32> = Vec::new();
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &_| {
            floats.resize(data.len(), 0.0);
            ring.fill(&mut floats, channels);
            convert(&floats, data);
        },
        said.callback(),
        None,
    )
}

/// Where a stream's errors go: said once each, kept for the host, and a device that went away
/// marked dead, so the sink stops feeding it.
struct Said<'a> {
    errors: &'a Arc<StreamErrors>,
    alive: &'a Arc<AtomicBool>,
}

impl Said<'_> {
    fn callback(&self) -> impl FnMut(cpal::StreamError) + Send + 'static {
        let (errors, alive) = (Arc::clone(self.errors), Arc::clone(self.alive));
        move |e| {
            if let Some(line) = errors.first(&e.to_string()) {
                eprintln!("{line}");
            }
            if matches!(e, cpal::StreamError::DeviceNotAvailable) {
                alive.store(false, Ordering::Relaxed);
            }
        }
    }
}

/// The emulator's float samples as the device's format.
fn convert<T>(from: &[f32], to: &mut [T])
where
    T: cpal::Sample + cpal::FromSample<f32>,
{
    for (d, s) in to.iter_mut().zip(from) {
        *d = T::from_sample(*s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream error is said once, with the house prefix, and the last is kept for the host:
    /// cpal calls back for every one, and a device that went away printed the same line,
    /// prefixed `trs80-audio:`, many times a second.
    #[test]
    fn a_stream_error_is_said_once() {
        let errors = StreamErrors::default();
        assert_eq!(
            errors.first("the device went away").as_deref(),
            Some("trs80: audio stream: the device went away")
        );
        assert_eq!(errors.first("the device went away"), None);
        assert!(errors.first("something else").is_some());
        assert_eq!(errors.last().as_deref(), Some("something else"));
    }

    /// Every format a device may ask for gets the same signal: silence in the middle, full
    /// scale at the ends, in that format's own range. Only three formats were converted.
    #[test]
    fn every_sample_format_gets_the_same_signal() {
        let floats = [-1.0f32, 0.0, 1.0];
        let mut i32s = [0i32; 3];
        convert(&floats, &mut i32s);
        assert!(
            i32s[0] < -(1 << 30) && i32s[1] == 0 && i32s[2] > 1 << 30,
            "{i32s:?}"
        );
        let mut u8s = [0u8; 3];
        convert(&floats, &mut u8s);
        assert!(u8s[0] < 2 && u8s[1] == 128 && u8s[2] > 253, "{u8s:?}");
        let mut f64s = [0f64; 3];
        convert(&floats, &mut f64s);
        assert_eq!(f64s, [-1.0, 0.0, 1.0]);
    }

    #[test]
    fn the_ring_holds_what_it_is_given_and_no_more() {
        let r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(r.queued(), 4, "capacity is respected");
        let mut out = [0.0f32; 4];
        r.fill(&mut out, 1);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(r.queued(), 0);
    }

    /// Each stage of opening the device says which it is. A thread that would not start, a
    /// format this cannot write and a stream that would not play all read "could not open the
    /// audio device", and the configuration's failure read "audio configuration".
    #[test]
    fn each_failure_names_its_stage() {
        let said: Vec<String> = [
            AudioError::NoDevice,
            AudioError::Config("x".into()),
            AudioError::Format("F64".into()),
            AudioError::Build("x".into()),
            AudioError::Thread("x".into()),
        ]
        .iter()
        .map(|e| e.to_string())
        .collect();
        let stages: std::collections::BTreeSet<&str> =
            said.iter().map(|s| s.split(':').next().unwrap()).collect();
        assert_eq!(stages.len(), said.len(), "{said:?}");
        assert!(
            said[1].starts_with("could not read the audio device's output configuration"),
            "{said:?}"
        );
        assert!(said[2].contains("F64"), "{said:?}");
    }

    /// An underrun fades rather than snapping to zero — writing silence into the
    /// middle of a waveform is exactly what makes an audible click.
    #[test]
    fn an_underrun_fades_instead_of_clicking() {
        let r = Ring::new(8);
        r.push(&[1.0]);
        let mut out = [0.0f32; 4];
        r.fill(&mut out, 1);
        assert_eq!(out[0], 1.0);
        assert!(out[1] < 1.0 && out[1] > 0.9, "decayed: {}", out[1]);
        assert!(out[3] < out[1], "still decaying");
        assert!(out[3] > 0.0, "not snapped to zero");
    }

    #[test]
    fn stereo_gets_the_same_signal_in_both_channels() {
        let r = Ring::new(8);
        r.push(&[0.5, -0.25]);
        let mut out = [0.0f32; 4];
        r.fill(&mut out, 2);
        assert_eq!(out, [0.5, 0.5, -0.25, -0.25]);
    }
}
