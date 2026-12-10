//! Wall-clock pacing.
//!
//! The pacer is the only thing in the whole program that sleeps, and the only thing
//! that reads a clock. Everything below it deals in T-states.

use std::time::{Duration, Instant};
use trs80_core::{CPU_HZ, CYCLES_PER_FRAME};

/// How fast emulated time should run against real time.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Speed {
    Paused,
    /// A multiple of the original machine's 1.774 MHz. `1.0` is authentic.
    Ratio(f64),
    /// As fast as the host can go.
    Unthrottled,
}

impl Speed {
    pub const AUTHENTIC: Speed = Speed::Ratio(1.0);

    /// The speed slider's low end, as every front end draws it: a tenth of real speed, on a
    /// logarithmic scale up to [`SLIDER_HIGH`](Self::SLIDER_HIGH). Max is a switch beside the
    /// slider rather than its far end. The window uses these; both phones' contract tests pin
    /// their sliders to them.
    pub const SLIDER_LOW: f64 = 0.1;
    /// The speed slider's high end: twenty times real speed.
    pub const SLIDER_HIGH: f64 = 20.0;

    /// What `parse` accepts, for a caller refusing something else. Kept beside the
    /// parser so the two cannot drift.
    pub const ACCEPTS: &'static str =
        "1x (authentic), max, pause, or a multiple such as 0.5x or 4x (1e-6 to 1e6)";

    pub fn parse(s: &str) -> Option<Speed> {
        match s.trim().to_ascii_lowercase().as_str() {
            "max" | "unthrottled" | "turbo" | "full" => Some(Speed::Unthrottled),
            "pause" | "paused" => Some(Speed::Paused),
            "authentic" | "real" | "realtime" | "1x" => Some(Speed::AUTHENTIC),
            other => {
                let n = other.strip_suffix('x').unwrap_or(other);
                n.parse::<f64>().ok().and_then(Speed::from_ratio)
            }
        }
    }

    /// A multiple of authentic speed, if it is one the pacer can keep: 1e-6 to 1e6.
    ///
    /// Bounded at both ends, not just above zero, and never NaN. `sleep_until` divides by the
    /// ratio and hands the result to `Duration::from_secs_f64`, which panics on a value too
    /// large for a Duration, so `--speed 1e-300` parsed cleanly and then killed the machine
    /// thread on the first slice. The bounds are far outside anything useful: 1e-6 is a
    /// millionth of authentic speed, where one emulated second takes eleven days, and past
    /// 1e6 the sleep rounds to nothing anyway. The parser and the phones' slider both come
    /// through here.
    pub fn from_ratio(ratio: f64) -> Option<Speed> {
        (1e-6..=1e6).contains(&ratio).then_some(Speed::Ratio(ratio))
    }

    /// What to write down so [`Speed::parse`] gives this speed back.
    ///
    /// Deliberately not [`Speed::label`], which says `"1x (authentic)"` — good to read on a
    /// status bar and rejected by the parser, so a settings file written from it would fail
    /// to load the next morning.
    pub fn spec(&self) -> String {
        match self {
            Speed::Paused => "pause".into(),
            Speed::Unthrottled => "max".into(),
            Speed::Ratio(r) => format!("{r}x"),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Speed::Paused => "paused".into(),
            Speed::Unthrottled => "max".into(),
            Speed::Ratio(r) if (*r - 1.0).abs() < 1e-9 => "1x (authentic)".into(),
            Speed::Ratio(r) => format!("{r}x"),
        }
    }
}

impl Default for Speed {
    fn default() -> Self {
        Speed::AUTHENTIC
    }
}

/// Real time a slice should take. Small enough that a command posted to the machine
/// thread is picked up promptly, large enough that the sleep overhead is noise.
const SLICE_WALL_MS: f64 = 8.0;

/// The longest the pacer sleeps at a time: a slice's worth of real time. A machine still ahead
/// of real time after it goes back round the loop, reading the mailbox, and sleeps again.
const LONGEST_SLEEP: Duration = Duration::from_millis(SLICE_WALL_MS as u64);

/// Beyond this much lag the pacer gives up on catching up and resynchronises.
///
/// Without it, a machine that was suspended — a closed laptop lid, a debugger
/// breakpoint in the host — would fast-forward through everything it missed on
/// resume, which races the real-time clock and destroys any tape operation in flight.
const MAX_LAG: Duration = Duration::from_millis(100);

pub struct Pacer {
    speed: Speed,
    cycle_origin: u64,
    time_origin: Instant,
    slice: u64,
    sleeper: spin_sleep::SpinSleeper,
    /// Measured emulated MHz, smoothed, for the status display.
    measured_mhz: f64,
    last_sample: Instant,
    last_sample_cycles: u64,
}

impl Pacer {
    pub fn new(speed: Speed, cycles: u64) -> Self {
        Pacer {
            speed,
            cycle_origin: cycles,
            time_origin: Instant::now(),
            slice: slice_for(speed),
            // Sleep coarsely, then spin the last stretch: a plain thread::sleep
            // overshoots by a millisecond or two on macOS, which is most of a slice.
            sleeper: spin_sleep::SpinSleeper::default(),
            measured_mhz: 0.0,
            last_sample: Instant::now(),
            last_sample_cycles: cycles,
        }
    }

    pub fn speed(&self) -> Speed {
        self.speed
    }

    pub fn is_paused(&self) -> bool {
        self.speed == Speed::Paused
    }

    /// The speed the machine has been running at, smoothed: none while paused.
    pub fn measured_mhz(&self) -> f64 {
        if self.is_paused() {
            0.0
        } else {
            self.measured_mhz
        }
    }

    pub fn set_speed(&mut self, speed: Speed, cycles: u64) {
        self.speed = speed;
        self.slice = slice_for(speed);
        self.resync(cycles);
    }

    /// Re-anchor emulated time to now, abandoning any accumulated debt.
    pub fn resync(&mut self, cycles: u64) {
        self.cycle_origin = cycles;
        self.time_origin = Instant::now();
        // The readout's window starts again too. Reaching back across a pause, or a change of
        // speed, its first sample after counted the time the machine was not running.
        self.last_sample = self.time_origin;
        self.last_sample_cycles = cycles;
    }

    /// The cycle this slice should reach.
    pub fn slice_target(&self, cycles: u64) -> u64 {
        cycles + self.slice.max(1)
    }

    /// Whether emulated time at `cycles` is ahead of real time, so the machine should wait
    /// before it runs on.
    pub fn ahead(&self, cycles: u64) -> bool {
        self.deadline(cycles).is_some_and(|d| d > Instant::now())
    }

    /// When real time reaches emulated time at `cycles`; none when the speed is not a ratio.
    /// Computed from the origin rather than by accumulating per-slice sleeps, so rounding
    /// error cannot build up.
    fn deadline(&self, cycles: u64) -> Option<Instant> {
        let Speed::Ratio(ratio) = self.speed else {
            return None; // unthrottled and paused both skip the sleep entirely
        };
        let emulated = (cycles.saturating_sub(self.cycle_origin)) as f64 / (CPU_HZ as f64 * ratio);
        Some(self.time_origin + Duration::from_secs_f64(emulated))
    }

    /// Sleep toward the moment emulated time and real time agree again, for at most a slice's
    /// worth of real time, 8 ms.
    ///
    /// Never longer: a slice is at least 512 cycles, which at a speed of a thousandth takes
    /// over half a second, and at the millionth the parser accepts nearly five minutes. A
    /// sleep to the deadline left the mailbox unread all that time, so every frame, button
    /// and shutdown waited on it. The runner asks [`Pacer::ahead`] and sleeps again.
    pub fn sleep_until(&mut self, cycles: u64) {
        self.sample(cycles);
        let Some(deadline) = self.deadline(cycles) else {
            return;
        };
        let now = Instant::now();
        if deadline > now {
            self.sleeper.sleep((deadline - now).min(LONGEST_SLEEP));
        } else if now - deadline > MAX_LAG {
            self.resync(cycles);
        }
        // Lag under MAX_LAG needs no action: the next deadline is already in the
        // past, so slices run back to back until the machine has caught up.
    }

    fn sample(&mut self, cycles: u64) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_sample);
        if dt < Duration::from_millis(250) {
            return;
        }
        let dc = cycles.saturating_sub(self.last_sample_cycles);
        let mhz = dc as f64 / dt.as_secs_f64() / 1e6;
        // Light smoothing so the readout does not flicker.
        self.measured_mhz = if self.measured_mhz == 0.0 {
            mhz
        } else {
            self.measured_mhz * 0.7 + mhz * 0.3
        };
        self.last_sample = now;
        self.last_sample_cycles = cycles;
    }
}

/// Slice size in emulated cycles, chosen so a slice takes a fixed amount of *real*
/// time at any speed.
///
/// This is what keeps input latency at 8 ms whether the machine is running at 0.1x or
/// 1x. Sizing the slice in emulated time instead — one video frame, say — would mean
/// 166 ms of latency in slow motion.
fn slice_for(speed: Speed) -> u64 {
    match speed {
        Speed::Paused => 0,
        Speed::Unthrottled => CYCLES_PER_FRAME,
        Speed::Ratio(r) => {
            ((CPU_HZ as f64 * r * SLICE_WALL_MS / 1000.0) as u64).clamp(512, CYCLES_PER_FRAME)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a speed may be is said in the words the settings file is written in: every word
    /// `ACCEPTS` names parses, and everything `spec` writes is a word it names. It named
    /// `authentic` and left out `1x`, which is what gets written; the help said "any
    /// multiplier", and the agent's schema "realtime".
    #[test]
    fn the_speeds_are_named_as_they_are_written() {
        for word in ["1x", "max", "pause", "0.5x", "4x"] {
            assert!(Speed::ACCEPTS.contains(word), "{word}");
            assert!(Speed::parse(word).is_some(), "{word}");
        }
        for speed in [Speed::Paused, Speed::Unthrottled, Speed::AUTHENTIC] {
            assert!(Speed::ACCEPTS.contains(&speed.spec()), "{}", speed.spec());
        }
    }

    /// The readout says nothing while paused, and the truth as soon as the machine runs again.
    /// It kept the last speed through a pause, then dipped after it: the first sample's window
    /// reached back across the whole pause.
    #[test]
    fn the_readout_is_nothing_while_paused_and_true_after() {
        let quarter = CPU_HZ / 4;
        let mut p = Pacer::new(Speed::AUTHENTIC, 0);
        std::thread::sleep(Duration::from_millis(260));
        p.sleep_until(quarter);
        let before = p.measured_mhz();
        assert!(before > 0.5, "{before}");

        p.set_speed(Speed::Paused, quarter);
        assert_eq!(p.measured_mhz(), 0.0, "a paused machine runs at no speed");
        std::thread::sleep(Duration::from_millis(1500));

        // The same quarter of a second's work in the same time: the same speed, give or take
        // a busy machine's sleep. Counted from before the pause it read a fraction of that.
        p.set_speed(Speed::AUTHENTIC, quarter);
        std::thread::sleep(Duration::from_millis(260));
        p.sleep_until(quarter * 2);
        assert!(
            p.measured_mhz() >= before * 0.8,
            "dipped after the pause: {} after {before}",
            p.measured_mhz()
        );
    }

    #[test]
    fn speed_parses_the_forms_a_user_would_type() {
        assert_eq!(Speed::parse("max"), Some(Speed::Unthrottled));
        assert_eq!(Speed::parse("1x"), Some(Speed::AUTHENTIC));
        assert_eq!(Speed::parse("0.25"), Some(Speed::Ratio(0.25)));
        assert_eq!(Speed::parse("4x"), Some(Speed::Ratio(4.0)));
        assert_eq!(Speed::parse("authentic"), Some(Speed::AUTHENTIC));
        assert_eq!(Speed::parse("-1"), None);
        assert_eq!(Speed::parse("fast"), None);
    }

    /// A ratio can be positive and still be unusable. `sleep_until` divides by it and
    /// hands the result to `Duration::from_secs_f64`, which panics rather than
    /// saturating — so a value that got past `parse` took the machine thread down on
    /// the first slice instead of being refused at the command line.
    #[test]
    fn absurd_speeds_are_refused_rather_than_panicking_later() {
        // `0` and `NaN` were already refused by the `> 0.0` test. These are the three
        // that got through it.
        for s in ["1e-300", "1e300", "inf"] {
            assert_eq!(Speed::parse(s), None, "{s} should not parse");
        }
        // The bounds themselves stay usable, and so does everything between them.
        for s in ["1e-6", "1e6", "0.001", "1000"] {
            assert!(Speed::parse(s).is_some(), "{s} should parse");
        }

        // What made it fatal: this is the arithmetic `sleep_until` performs, on the
        // value that used to reach it. The Duration does not exist, and
        // `from_secs_f64` panics where `try_from_secs_f64` reports.
        let emulated = 1_000_000.0 / (CPU_HZ as f64 * 1e-300);
        assert!(Duration::try_from_secs_f64(emulated).is_err());
    }

    #[test]
    fn slices_take_the_same_real_time_at_every_speed() {
        // Roughly 8 ms of wall clock, which is what bounds input latency.
        let at = |r: f64| slice_for(Speed::Ratio(r)) as f64 / (CPU_HZ as f64 * r) * 1000.0;
        assert!((at(1.0) - SLICE_WALL_MS).abs() < 0.1);
        assert!((at(0.1) - SLICE_WALL_MS).abs() < 0.1);
        // Above about 2x the slice hits the one-frame ceiling and stops growing.
        assert_eq!(slice_for(Speed::Ratio(100.0)), CYCLES_PER_FRAME);
        assert_eq!(slice_for(Speed::Paused), 0);
    }

    #[test]
    fn unthrottled_never_sleeps() {
        let mut p = Pacer::new(Speed::Unthrottled, 0);
        let start = Instant::now();
        for i in 1..50u64 {
            p.sleep_until(i * CYCLES_PER_FRAME);
        }
        assert!(start.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn a_long_stall_resyncs_instead_of_fast_forwarding() {
        let mut p = Pacer::new(Speed::AUTHENTIC, 0);
        // Pretend the host was suspended for a second: the machine is far behind.
        p.time_origin -= Duration::from_secs(1);
        let start = Instant::now();
        p.sleep_until(0);
        assert!(
            start.elapsed() < Duration::from_millis(20),
            "must not try to catch up"
        );
        // Having resynced, the next slice paces normally again.
        assert!(p.time_origin.elapsed() < Duration::from_millis(20));
    }
}
