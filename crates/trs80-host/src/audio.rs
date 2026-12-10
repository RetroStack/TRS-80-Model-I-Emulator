//! Turning cassette-port transitions into sound.
//!
//! # An integrating resampler, not a sampler
//!
//! Sample boundaries land on integer cycles via Bresenham, so the integral of a
//! piecewise-constant signal over one sample period is an exact integer sum:
//!
//! ```text
//! acc  += (LEVEL_MV[level] - REST_MV) * cycles_at_that_level
//! frame = acc / cycles_in_this_sample
//! ```
//!
//! A transition halfway through a sample therefore yields exactly the mean of the two
//! levels rather than whichever one happened to be current at the sampling instant.
//! That matters here more than in most emulators: the ROM's tape pulse is only 256 us
//! wide — about eleven samples at 44.1 kHz — and a game's tone loop can toggle far
//! faster than that.
//!
//! Subtracting `REST_MV` is what makes silence exactly zero. The DAC's rest level is
//! 0.46 V, not 0 V, so a naive mapping would put a large DC offset on every idle
//! machine.
//!
//! # Speed
//!
//! `den = device_rate / ratio` makes generation wall-clock-correct at any throttled
//! speed for free: at 4x the machine produces four times the cycles per wall second
//! and we produce four times fewer samples per cycle, so the device still receives
//! 44,100 frames per wall second — pitched up 4x, which is what a tape deck run at 4x
//! actually sounds like.
//!
//! Unthrottled has no ratio to resample against, so it produces nothing and fades to
//! silence. Every `Pace::Turbo` agent run is therefore automatically silent, which is
//! the behaviour you want when a run of two emulated minutes finishes in 30 ms.

use crate::pacer::Speed;
use trs80_core::cassette::CasEvent;
use trs80_core::{CPU_HZ, LEVEL_MV, REST_MV};

/// Where generated PCM goes. Implemented outside this crate so no platform audio
/// library is linked here — `cargo test --workspace` must run on a headless box.
pub trait AudioSink: Send {
    fn sample_rate(&self) -> u32;
    /// Frames currently queued in the device's ring, for the drift servo.
    fn queued(&self) -> usize;
    /// Free space. The bridge produces at most this many frames and counts the rest.
    fn free(&self) -> usize;
    /// Append mono frames. Must not block and must not allocate.
    fn push(&mut self, frames: &[f32]);
    /// The last thing that went wrong with the device, in words, if anything has.
    fn trouble(&self) -> Option<String> {
        None
    }
}

/// Ratios outside this range are not music, they are noise; mute instead.
const MIN_RATIO: f64 = 0.1;
const MAX_RATIO: f64 = 8.0;
/// Target queue depth as a fraction of ring capacity, for the servo.
const TARGET_FILL: f64 = 0.3;

/// Generates PCM from cassette-port transitions and feeds a sink.
pub struct AudioBridge {
    sink: Box<dyn AudioSink>,
    /// Cycles per sample as an exact rational: `CPU_HZ / den`.
    den: u64,
    err: u64,
    sample_len: u64,
    filled: u64,
    acc: i64,
    cursor: u64,
    level: u8,
    /// One-pole DC blocker. A tone loop toggling `0 <-> 2` sits 230 mV below rest,
    /// and a real amplifier is AC-coupled; without this the offset eats headroom and
    /// the loop ending produces a thump.
    dc_x: f32,
    dc_y: f32,
    buf: Vec<f32>,
    pub volume: f32,
    pub muted: bool,
    /// Frames dropped because the device could not take them.
    pub xruns: u64,
}

impl AudioBridge {
    /// The last thing that went wrong with the device, in words, if anything has.
    pub fn trouble(&self) -> Option<String> {
        self.sink.trouble()
    }

    pub fn new(sink: Box<dyn AudioSink>) -> Self {
        let rate = sink.sample_rate().max(1) as u64;
        let mut b = AudioBridge {
            sink,
            den: rate,
            err: 0,
            sample_len: 1,
            filled: 0,
            acc: 0,
            cursor: 0,
            level: 0,
            dc_x: 0.0,
            dc_y: 0.0,
            buf: Vec::with_capacity(4096),
            volume: 0.5,
            muted: false,
            xruns: 0,
        };
        b.next_sample_len();
        b
    }

    pub fn sample_rate(&self) -> u32 {
        self.sink.sample_rate()
    }

    /// Recompute the resampling ratio for a speed, or report that we should be silent.
    fn set_speed(&mut self, speed: Speed) -> bool {
        let ratio = match speed {
            Speed::Ratio(r) if (MIN_RATIO..=MAX_RATIO).contains(&r) => r,
            _ => return false,
        };
        // Servo the rate by up to half a percent from the device's queue depth. The
        // host audio clock and the pacer's clock are not synchronous, and without
        // this there is an underrun and an audible click every few seconds — which no
        // test will ever catch.
        let capacity = (self.sink.queued() + self.sink.free()).max(1) as f64;
        let target = capacity * TARGET_FILL;
        let drift = ((self.sink.queued() as f64 - target) / target).clamp(-1.0, 1.0);
        // A larger `den` means shorter samples and so *more* frames per emulated
        // cycle. So a queue running dry (drift negative) has to raise it, and one
        // backing up has to lower it — note the minus.
        let den = (self.sink.sample_rate() as f64 / ratio) * (1.0 - 0.005 * drift);
        self.den = den.max(1.0) as u64;
        true
    }

    fn next_sample_len(&mut self) {
        let whole = CPU_HZ / self.den;
        let rem = CPU_HZ % self.den;
        self.err += rem;
        if self.err >= self.den {
            self.err -= self.den;
            self.sample_len = whole + 1;
        } else {
            self.sample_len = whole.max(1);
        }
    }

    /// Consume a slice of transitions and produce sound up to `now`.
    pub fn feed(&mut self, events: &[CasEvent], now: u64, speed: Speed) {
        // A snapshot restore rewinds the clock; resync rather than integrating a
        // negative interval.
        if self.cursor > now {
            self.cursor = now;
            self.acc = 0;
            self.filled = 0;
        }

        if !self.set_speed(speed) || self.muted {
            // Nothing to resample against, or the user asked for quiet. Keep the
            // cursor with the machine so resuming does not integrate the whole gap.
            self.cursor = now;
            self.acc = 0;
            self.filled = 0;
            self.buf.clear();
            return;
        }

        self.buf.clear();
        for ev in events {
            if let CasEvent::Level { cycle, level } = ev {
                self.advance_to(*cycle);
                self.level = level & 3;
            }
        }
        self.advance_to(now);

        let free = self.sink.free();
        if self.buf.len() > free {
            self.xruns += (self.buf.len() - free) as u64;
            self.buf.truncate(free);
        }
        if !self.buf.is_empty() {
            let frames = std::mem::take(&mut self.buf);
            self.sink.push(&frames);
            self.buf = frames;
            self.buf.clear();
        }
    }

    fn advance_to(&mut self, target: u64) {
        while self.cursor < target {
            let need = self.sample_len - self.filled;
            let step = need.min(target - self.cursor);
            self.acc += (LEVEL_MV[self.level as usize] as i64 - REST_MV as i64) * step as i64;
            self.filled += step;
            self.cursor += step;
            if self.filled >= self.sample_len {
                let mv = self.acc / self.sample_len as i64;
                self.emit(mv as f32 / LEVEL_MV[1] as f32);
                self.acc = 0;
                self.filled = 0;
                self.next_sample_len();
            }
        }
    }

    fn emit(&mut self, x: f32) {
        // y[n] = x[n] - x[n-1] + R*y[n-1], R ~ 0.997 -> a corner near 20 Hz at 44 kHz.
        let y = x - self.dc_x + 0.997 * self.dc_y;
        self.dc_x = x;
        self.dc_y = y;
        self.buf.push((y * self.volume).clamp(-1.0, 1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Captured {
        frames: Vec<f32>,
    }

    /// A device whose ring sits wherever we tell it. `CAPACITY * TARGET_FILL` means
    /// the drift servo is neutral, which is what isolates the resampling arithmetic
    /// from the servo; `servo_*` below tests the servo on its own.
    struct TestSink {
        rate: u32,
        capacity: usize,
        queued: usize,
        out: Arc<Mutex<Captured>>,
    }

    impl AudioSink for TestSink {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn queued(&self) -> usize {
            self.queued
        }
        fn free(&self) -> usize {
            self.capacity - self.queued
        }
        fn push(&mut self, frames: &[f32]) {
            self.out.lock().unwrap().frames.extend_from_slice(frames);
        }
    }

    const CAPACITY: usize = 1 << 20;

    fn bridge_with(rate: u32, queued: usize) -> (AudioBridge, Arc<Mutex<Captured>>) {
        let out = Arc::new(Mutex::new(Captured::default()));
        let mut b = AudioBridge::new(Box::new(TestSink {
            rate,
            capacity: CAPACITY,
            queued,
            out: out.clone(),
        }));
        // Take volume out of the picture for the arithmetic tests.
        b.volume = 1.0;
        (b, out)
    }

    fn bridge(rate: u32) -> (AudioBridge, Arc<Mutex<Captured>>) {
        bridge_with(rate, (CAPACITY as f64 * TARGET_FILL) as usize)
    }

    /// The property that distinguishes an integrator from a sampler: a transition at
    /// the midpoint of a sample yields the exact mean of the two levels.
    #[test]
    fn a_transition_mid_sample_yields_the_mean_of_both_levels() {
        let (mut b, out) = bridge(44_100);
        b.dc_y = 0.0;
        let step = CPU_HZ / 44_100; // 40 cycles per sample
                                    // Sit at rest, then switch to level 1 exactly halfway through sample 2.
        let half = step / 2;
        b.feed(
            &[CasEvent::Level {
                cycle: step + half,
                level: 1,
            }],
            step * 3,
            Speed::Ratio(1.0),
        );
        let frames = &out.lock().unwrap().frames;
        assert!(frames.len() >= 2);
        // Sample 0 is pure rest, so exactly zero.
        assert!(
            frames[0].abs() < 1e-6,
            "rest should be silent: {}",
            frames[0]
        );
        // Sample 1 is half rest, half +390 mV, so half of 390/850.
        let expect = 0.5 * (LEVEL_MV[1] - REST_MV) as f32 / LEVEL_MV[1] as f32;
        assert!(
            (frames[1] - expect).abs() < 0.02,
            "expected about {expect}, got {}",
            frames[1]
        );
    }

    #[test]
    fn silence_at_rest_is_exactly_zero() {
        let (mut b, out) = bridge(44_100);
        b.feed(&[], CPU_HZ / 100, Speed::Ratio(1.0));
        let frames = &out.lock().unwrap().frames;
        assert!(!frames.is_empty());
        assert!(
            frames.iter().all(|f| f.abs() < 1e-6),
            "an idle machine must be silent"
        );
    }

    /// One emulated second at 1x must produce one second of audio.
    #[test]
    fn the_frame_rate_closes_over_a_second() {
        let (mut b, out) = bridge(44_100);
        b.feed(&[], CPU_HZ, Speed::Ratio(1.0));
        let n = out.lock().unwrap().frames.len();
        assert!(n.abs_diff(44_100) <= 2, "produced {n} frames");
    }

    /// At 4x the machine makes four times the cycles per wall second, so we make four
    /// times fewer frames per cycle and the device still runs at its own rate.
    #[test]
    fn a_faster_machine_produces_proportionally_fewer_frames() {
        let (mut b, out) = bridge(44_100);
        b.feed(&[], CPU_HZ, Speed::Ratio(4.0));
        let n = out.lock().unwrap().frames.len();
        assert!(n.abs_diff(11_025) <= 4, "produced {n} frames");
    }

    #[test]
    fn unthrottled_and_paused_produce_nothing() {
        for speed in [Speed::Unthrottled, Speed::Paused, Speed::Ratio(50.0)] {
            let (mut b, out) = bridge(44_100);
            b.feed(&[], CPU_HZ, speed);
            assert!(
                out.lock().unwrap().frames.is_empty(),
                "{speed:?} should be silent"
            );
        }
    }

    #[test]
    fn muting_stops_output_without_losing_the_clock() {
        let (mut b, out) = bridge(44_100);
        b.muted = true;
        b.feed(&[], CPU_HZ, Speed::Ratio(1.0));
        assert!(out.lock().unwrap().frames.is_empty());
        b.muted = false;
        b.feed(&[], CPU_HZ * 2, Speed::Ratio(1.0));
        let n = out.lock().unwrap().frames.len();
        assert!(n.abs_diff(44_100) <= 2, "resumed cleanly: {n} frames");
    }

    /// A tone loop must come out at the frequency it went in at.
    #[test]
    fn a_square_wave_survives_at_its_own_frequency() {
        let (mut b, out) = bridge(44_100);
        let hz = 1000u64;
        let half = CPU_HZ / (hz * 2);
        let mut evs = Vec::new();
        let mut t = 0u64;
        for _ in 0..200 {
            evs.push(CasEvent::Level { cycle: t, level: 2 });
            evs.push(CasEvent::Level {
                cycle: t + half,
                level: 0,
            });
            t += half * 2;
        }
        b.feed(&evs, t, Speed::Ratio(1.0));
        let frames = out.lock().unwrap().frames.clone();
        // Count zero crossings; 200 cycles of a square wave gives ~200 upward ones.
        let crossings = frames
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        assert!(
            crossings.abs_diff(200) < 12,
            "expected about 200 cycles, counted {crossings}"
        );
    }

    /// The servo is what keeps the device's clock and the pacer's clock together.
    /// Without it there is an underrun and an audible click every few seconds, and no
    /// test would ever catch that — so test the correction directly.
    #[test]
    fn the_drift_servo_pushes_the_rate_the_right_way() {
        let target = (CAPACITY as f64 * TARGET_FILL) as usize;

        // Queue running dry: produce slightly faster to refill it.
        let (mut lean, out_lean) = bridge_with(44_100, target / 2);
        lean.feed(&[], CPU_HZ, Speed::Ratio(1.0));
        let dry = out_lean.lock().unwrap().frames.len();

        let (mut level, out_level) = bridge_with(44_100, target);
        level.feed(&[], CPU_HZ, Speed::Ratio(1.0));
        let balanced = out_level.lock().unwrap().frames.len();

        // Queue backing up: produce slightly slower to drain it.
        let (mut full, out_full) = bridge_with(44_100, target * 2);
        full.feed(&[], CPU_HZ, Speed::Ratio(1.0));
        let backed_up = out_full.lock().unwrap().frames.len();

        assert!(
            dry > balanced && balanced > backed_up,
            "servo should order these: dry={dry} balanced={balanced} backed_up={backed_up}"
        );
        // And the correction stays inaudible: well under one percent either way.
        assert!(dry - backed_up < 44_100 / 50, "correction too coarse");
    }

    #[test]
    fn rewinding_the_clock_does_not_produce_a_burst() {
        let (mut b, out) = bridge(44_100);
        b.feed(&[], CPU_HZ, Speed::Ratio(1.0));
        let before = out.lock().unwrap().frames.len();
        // A snapshot restore puts the machine back at cycle 1000.
        b.feed(&[], 1_000, Speed::Ratio(1.0));
        let after = out.lock().unwrap().frames.len();
        assert_eq!(before, after, "no frames from a rewound clock");
    }
}
