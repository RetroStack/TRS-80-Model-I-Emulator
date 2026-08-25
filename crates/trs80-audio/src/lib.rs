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

/// Ring capacity in frames — about 200 ms at 44.1 kHz. Long enough to ride out a
/// scheduling hiccup, short enough that keystrokes do not feel delayed.
const CAPACITY_MS: usize = 200;

#[derive(Debug)]
pub enum AudioError {
    NoDevice,
    Config(String),
    Build(String),
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioError::NoDevice => write!(f, "no audio output device"),
            AudioError::Config(e) => write!(f, "audio configuration: {e}"),
            AudioError::Build(e) => write!(f, "could not open the audio device: {e}"),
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

/// A handle the emulator thread holds. Dropping it stops the stream.
pub struct CpalSink {
    ring: Arc<Ring>,
    rate: u32,
    stop: Arc<(Mutex<bool>, Condvar)>,
    alive: Arc<AtomicBool>,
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
    let supported = device
        .default_output_config()
        .map_err(|e| AudioError::Config(e.to_string()))?;
    let rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let ring = Arc::new(Ring::new(rate as usize * CAPACITY_MS / 1000));
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let alive = Arc::new(AtomicBool::new(true));

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    {
        let ring = Arc::clone(&ring);
        let stop = Arc::clone(&stop);
        let alive = Arc::clone(&alive);
        std::thread::Builder::new()
            .name("trs80-audio".into())
            .spawn(move || {
                let err_fn = |e| eprintln!("trs80-audio: stream error: {e}");
                let build = match format {
                    cpal::SampleFormat::F32 => {
                        let r = Arc::clone(&ring);
                        device.build_output_stream(
                            &config,
                            move |data: &mut [f32], _: &_| r.fill(data, channels),
                            err_fn,
                            None,
                        )
                    }
                    cpal::SampleFormat::I16 => {
                        let r = Arc::clone(&ring);
                        device.build_output_stream(
                            &config,
                            move |data: &mut [i16], _: &_| {
                                let mut tmp = vec![0.0f32; data.len()];
                                r.fill(&mut tmp, channels);
                                for (d, s) in data.iter_mut().zip(&tmp) {
                                    *d = (s * 32767.0) as i16;
                                }
                            },
                            err_fn,
                            None,
                        )
                    }
                    cpal::SampleFormat::U16 => {
                        let r = Arc::clone(&ring);
                        device.build_output_stream(
                            &config,
                            move |data: &mut [u16], _: &_| {
                                let mut tmp = vec![0.0f32; data.len()];
                                r.fill(&mut tmp, channels);
                                for (d, s) in data.iter_mut().zip(&tmp) {
                                    *d = ((s * 32767.0) as i32 + 32768) as u16;
                                }
                            },
                            err_fn,
                            None,
                        )
                    }
                    other => Err(cpal::BuildStreamError::BackendSpecific {
                        err: cpal::BackendSpecificError {
                            description: format!("unsupported sample format {other:?}"),
                        },
                    }),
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
                        let _ = ready_tx.send(Err(e.to_string()));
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
            .map_err(|e| AudioError::Build(e.to_string()))?;
    }

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Box::new(CpalSink {
            ring,
            rate,
            stop,
            alive,
        })),
        Ok(Err(e)) => Err(AudioError::Build(e)),
        Err(_) => Err(AudioError::Build("audio thread exited".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
