//! Turning cassette-port output into something an agent can read.
//!
//! The Model I has no sound hardware; games make noise by toggling the cassette DAC,
//! which is the same port a tape uses. An LLM cannot listen to a waveform, and PCM
//! costs thousands of tokens, so the transition log is segmented into tones instead:
//! a handful of rows saying what was played, at what pitch, for how long.
//!
//! # Finding the pitch
//!
//! Counting raw transitions gives the wrong answer, because one *cycle* of the
//! waveform is several of them — the ROM's tape pulse alone is three (`1 -> 2 -> 0`).
//! Instead the DAC codes are mapped to their real voltages and upward crossings of
//! the window's midpoint are counted, which is what a comparator listening to the
//! jack would do.
//!
//! That midpoint is a running min/max rather than the 0.46 V rest level, and it has
//! to be: a game toggling `0 <-> 2` never rises above rest at all, so a fixed
//! reference would report silence. With an adaptive one, a tape leader reads as a
//! clean 500 Hz and a tone loop reads as its true frequency.

use crate::{CPU_HZ, LEVEL_MV};
use alloc::vec::Vec;

/// What a stretch of output sounded like.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A steady pitch: the intervals between crossings held together.
    Tone,
    /// Something was happening, but not at a stable pitch.
    Noise,
}

/// One stretch of roughly constant character.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Segment {
    pub start_us: u64,
    pub dur_us: u64,
    pub hz: u32,
    pub kind: Kind,
}

/// Anything shorter than this is a click, not a note, and is folded away.
const MIN_SEGMENT_US: u64 = 4_000;
/// A gap this long ends a segment.
const GAP_US: u64 = 30_000;

/// The fewest uneven intervals that make a stretch of noise.
const MIN_NOISE_INTERVALS: u64 = 3;

/// A note shorter than this beside noise is part of the noise. Toggling at random holds an
/// interval steady for a few crossings now and then, and each of those read as a little note
/// splitting one stretch of noise into several.
const FRAGMENT_US: u64 = 12_000;

fn cycles_to_us(c: u64) -> u64 {
    c * 1_000_000 / CPU_HZ
}

/// Segment a run of DAC level changes into tones.
///
/// `levels` must be ordered by cycle. Returns at most `limit` segments, merging the
/// least significant neighbours if there are more, so the summary stays cheap to read
/// no matter how busy the audio was.
pub fn segment(levels: &[(u64, u8)], limit: usize) -> Vec<Segment> {
    if levels.len() < 4 {
        return Vec::new();
    }

    // Midpoint of the voltage range actually used, which is what makes a `0 <-> 2`
    // tone loop detectable at all.
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    for &(_, l) in levels {
        let mv = LEVEL_MV[(l & 3) as usize] as i32;
        lo = lo.min(mv);
        hi = hi.max(mv);
    }
    if hi <= lo {
        return Vec::new();
    }
    let mid = (lo + hi) / 2;

    // Upward crossings of the midpoint: one per cycle of the waveform.
    let mut crossings: Vec<u64> = Vec::new();
    let mut prev_mv = LEVEL_MV[(levels[0].1 & 3) as usize] as i32;
    for &(cycle, l) in &levels[1..] {
        let mv = LEVEL_MV[(l & 3) as usize] as i32;
        if prev_mv <= mid && mv > mid {
            crossings.push(cycle);
        }
        prev_mv = mv;
    }
    if crossings.len() < 3 {
        return Vec::new();
    }

    // Group into runs whose crossing interval holds steady. A run too short to be a note is
    // irregular, and irregular runs next to each other gather into one stretch of noise:
    // each used to end at the first uneven interval, too short to keep, so audio that never
    // settled read as silence.
    let mut segments: Vec<Segment> = Vec::new();
    let mut noise = Noise::default();
    let mut run = Run::at(crossings[0]);
    let gap_cycles = cycles_to_us_inv(GAP_US);

    for w in crossings.windows(2) {
        let gap = w[1] - w[0];
        if gap > gap_cycles {
            // A silence ends whatever was playing, noise included.
            run.close(&mut segments, &mut noise, &crossings);
            noise.flush(&mut segments, &crossings);
            run = Run::at(w[1]);
        } else if run.period == 0 {
            // The first interval of a run is its pitch.
            run.period = gap;
            run.count += 1;
        } else if gap * 4 > run.period * 3 && gap * 3 < run.period * 4 {
            // Smooth the estimate so slow vibrato does not split a note in two.
            run.period = (run.period * 3 + gap) / 4;
            run.count += 1;
        } else {
            run.close(&mut segments, &mut noise, &crossings);
            // The crossing that ended the old run begins the new one, so the new run's first
            // period is in it. Started a crossing later, it lost that period.
            run = Run {
                start: w[0],
                last: w[0],
                period: gap,
                count: 2,
            };
        }
        run.last = w[1];
    }
    run.close(&mut segments, &mut noise, &crossings);
    noise.flush(&mut segments, &crossings);

    segments.retain(|s| s.dur_us >= MIN_SEGMENT_US);
    absorb_fragments(&mut segments);
    merge_similar(&mut segments);
    cap(&mut segments, limit);
    segments
}

/// Reduce to `limit` segments without losing the tail.
///
/// Truncating here would have been simpler, but it makes the summary lie twice over:
/// `describe` sums the durations it can see, so the caller reads a total that is a
/// fraction of the real one, and every note past the cap vanishes with nothing saying
/// so. Averaging the survivors together would be worse still — it reports pitches that
/// were never played.
///
/// So the first `limit - 1` segments are kept exactly as measured, and everything after
/// them collapses into one trailing row spanning to the end of the audio. Its pitch is
/// meaningless by construction, which is what [`Kind::Noise`] is for.
fn cap(segments: &mut Vec<Segment>, limit: usize) {
    if limit == 0 {
        segments.clear();
        return;
    }
    if segments.len() <= limit {
        return;
    }
    let tail = &segments[limit - 1..];
    let start_us = tail[0].start_us;
    let last = tail[tail.len() - 1];
    let end_us = last.start_us + last.dur_us;
    // Loudest-by-duration pitch, so the row still says roughly where the energy was.
    let hz = tail
        .iter()
        .max_by_key(|s| s.dur_us)
        .map(|s| s.hz)
        .unwrap_or(0);
    let folded = Segment {
        start_us,
        dur_us: end_us - start_us,
        hz,
        kind: Kind::Noise,
    };
    segments.truncate(limit - 1);
    segments.push(folded);
}

fn cycles_to_us_inv(us: u64) -> u64 {
    us * CPU_HZ / 1_000_000
}

/// Crossings whose interval has held steady, from `start` to `last`.
struct Run {
    start: u64,
    last: u64,
    /// The smoothed interval, or 0 before the run has one.
    period: u64,
    count: u64,
}

impl Run {
    fn at(crossing: u64) -> Run {
        Run {
            start: crossing,
            last: crossing,
            period: 0,
            count: 1,
        }
    }

    /// End the run: a note if it held for three crossings and long enough to be heard,
    /// otherwise part of the noise around it.
    fn close(&self, out: &mut Vec<Segment>, noise: &mut Noise, crossings: &[u64]) {
        let heard = self.last - self.start >= cycles_to_us_inv(MIN_SEGMENT_US);
        if self.count >= 3 && heard {
            noise.flush(out, crossings);
            push_segment(out, self.start, self.last, self.period, self.count, true);
        } else {
            noise.take(self.start, self.last);
        }
    }
}

/// Irregular runs gathered into one stretch, from the first crossing to the last.
#[derive(Default)]
struct Noise(Option<(u64, u64)>);

impl Noise {
    fn take(&mut self, start: u64, last: u64) {
        let from = self.0.map_or(start, |(s, _)| s);
        self.0 = Some((from, last));
    }

    /// End the stretch as one [`Kind::Noise`] segment, at the mean rate its crossings came.
    fn flush(&mut self, out: &mut Vec<Segment>, crossings: &[u64]) {
        let Some((start, end)) = self.0.take() else {
            return;
        };
        if end <= start {
            return;
        }
        let first = crossings.partition_point(|&c| c < start);
        let past = crossings.partition_point(|&c| c <= end);
        let intervals = (past - first).saturating_sub(1) as u64;
        // An uneven interval or two between two notes is the change from one to the other,
        // not noise.
        if intervals < MIN_NOISE_INTERVALS {
            return;
        }
        out.push(Segment {
            start_us: cycles_to_us(start),
            dur_us: cycles_to_us(end - start),
            hz: (intervals * CPU_HZ / (end - start)) as u32,
            kind: Kind::Noise,
        });
    }
}

fn push_segment(
    out: &mut Vec<Segment>,
    start: u64,
    end: u64,
    period: u64,
    count: u64,
    steady: bool,
) {
    if end <= start || period == 0 {
        return;
    }
    out.push(Segment {
        start_us: cycles_to_us(start),
        dur_us: cycles_to_us(end - start),
        hz: (CPU_HZ / period) as u32,
        kind: if steady && count >= 3 {
            Kind::Tone
        } else {
            Kind::Noise
        },
    });
}

/// Fold noise next to noise, and a note shorter than [`FRAGMENT_US`] next to noise, into one
/// stretch of noise, at the mean rate across it.
fn absorb_fragments(segments: &mut Vec<Segment>) {
    let fragment = |s: &Segment| s.kind == Kind::Tone && s.dur_us < FRAGMENT_US;
    let mut i = 0;
    while i + 1 < segments.len() {
        let (a, b) = (segments[i], segments[i + 1]);
        let adjacent = b.start_us.saturating_sub(a.start_us + a.dur_us) < GAP_US;
        let joins = adjacent
            && ((a.kind == Kind::Noise && (b.kind == Kind::Noise || fragment(&b)))
                || (fragment(&a) && b.kind == Kind::Noise));
        if joins {
            let weighed = u64::from(a.hz) * a.dur_us + u64::from(b.hz) * b.dur_us;
            segments[i] = Segment {
                start_us: a.start_us,
                dur_us: b.start_us + b.dur_us - a.start_us,
                hz: (weighed / (a.dur_us + b.dur_us).max(1)) as u32,
                kind: Kind::Noise,
            };
            segments.remove(i + 1);
        } else {
            i += 1;
        }
    }
}

/// Fold together adjacent segments within a semitone or so of each other, so a note
/// with a little vibrato reads as one note rather than five.
fn merge_similar(segments: &mut Vec<Segment>) {
    let mut i = 0;
    while i + 1 < segments.len() {
        let (a, b) = (segments[i], segments[i + 1]);
        let close = a.hz.abs_diff(b.hz) * 16 < a.hz.max(1);
        let adjacent = b.start_us.saturating_sub(a.start_us + a.dur_us) < GAP_US;
        if close && adjacent && a.kind == b.kind {
            segments[i].dur_us = b.start_us + b.dur_us - a.start_us;
            segments.remove(i + 1);
        } else {
            i += 1;
        }
    }
}

/// Render segments as the compact block an agent sees.
///
/// Roughly thirty tokens for a complete answer to "what did it sound like", against
/// tens of thousands for the samples themselves.
pub fn describe(segments: &[Segment]) -> alloc::string::String {
    use alloc::format;
    use alloc::string::String;

    if segments.is_empty() {
        return String::from("audio silent");
    }
    let total: u64 = segments.iter().map(|s| s.dur_us).sum();
    let mut out = format!(
        "audio {} segment{}, {}ms total\n",
        segments.len(),
        if segments.len() == 1 { "" } else { "s" },
        total / 1000
    );
    for s in segments {
        let kind = match s.kind {
            Kind::Tone => "tone ",
            Kind::Noise => "noise",
        };
        out.push_str(&format!(
            "  {:>5}ms  {}  {:>5}Hz\n",
            s.dur_us / 1000,
            kind,
            s.hz
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build the level changes a `OUT 255,hi / delay / OUT 255,lo / delay` loop makes.
    fn square(hz: u32, ms: u64, from: u64, hi: u8, lo: u8) -> Vec<(u64, u8)> {
        let half = CPU_HZ / (hz as u64 * 2);
        let n = (ms * CPU_HZ / 1000) / (half * 2);
        let mut out = Vec::new();
        let mut t = from;
        for _ in 0..n {
            out.push((t, hi));
            out.push((t + half, lo));
            t += half * 2;
        }
        out
    }

    /// Toggling at no steady interval is noise, and is reported as one stretch of it. Each
    /// run ended at the first uneven interval and was too short to keep, so audio that never
    /// settled read as silence.
    #[test]
    fn toggling_at_random_is_one_stretch_of_noise() {
        let mut seed = 0x2545_F491u32;
        let mut t = 0u64;
        let mut levels = Vec::new();
        let mut hi = true;
        while t < 300 * CPU_HZ / 1000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            t += 100 + u64::from(seed >> 16) % 2_000;
            levels.push((t, if hi { 2 } else { 0 }));
            hi = !hi;
        }
        let segs = segment(&levels, 8);
        let longest = segs
            .iter()
            .max_by_key(|s| s.dur_us)
            .expect("something was heard");
        assert_eq!(longest.kind, Kind::Noise, "{segs:?}");
        assert!(longest.dur_us * 10 >= 300_000 * 8, "{segs:?}");
        assert!(longest.hz > 0, "{segs:?}");
    }

    /// A note that follows another starts at its own first crossing, with its first period in
    /// it. It began a crossing late, seeded with the interval between the two notes.
    #[test]
    fn a_second_note_starts_where_the_first_ends() {
        let mut levels = square(1000, 100, 0, 2, 0);
        let from = levels.last().unwrap().0 + CPU_HZ / 2000;
        levels.extend(square(2000, 100, from, 2, 0));
        let segs = segment(&levels, 8);
        assert_eq!(segs.len(), 2, "{segs:?}");
        // The second note's first upward crossing: half a period in, where it goes back up
        // from 0 V to rest.
        let first = (from + CPU_HZ / 4000) * 1_000_000 / CPU_HZ;
        assert!(segs[1].start_us.abs_diff(first) <= 1, "{segs:?}");
    }

    #[test]
    fn a_tone_loop_reports_its_pitch() {
        let levels = square(440, 200, 0, 2, 0);
        let segs = segment(&levels, 8);
        assert_eq!(segs.len(), 1, "{segs:?}");
        assert_eq!(segs[0].kind, Kind::Tone);
        assert!(segs[0].hz.abs_diff(440) < 8, "got {} Hz", segs[0].hz);
        assert!(segs[0].dur_us.abs_diff(200_000) < 10_000);
    }

    /// The common BASIC tone loop toggles between rest and 0 V and never rises above
    /// rest. A fixed reference would call this silence.
    #[test]
    fn a_loop_that_never_rises_above_rest_is_still_heard() {
        let levels = square(880, 100, 0, 0, 2);
        let segs = segment(&levels, 8);
        assert_eq!(segs.len(), 1, "{segs:?}");
        assert!(segs[0].hz.abs_diff(880) < 20, "got {} Hz", segs[0].hz);
    }

    #[test]
    fn two_notes_are_two_segments() {
        let mut levels = square(494, 120, 0, 2, 0);
        let end = levels.last().unwrap().0 + 10_000;
        levels.extend(square(988, 120, end, 2, 0));
        let segs = segment(&levels, 8);
        assert_eq!(segs.len(), 2, "{segs:?}");
        assert!(segs[0].hz.abs_diff(494) < 10);
        assert!(segs[1].hz.abs_diff(988) < 20);
    }

    /// A tape leader is a pulse train, three level changes per pulse. Its pitch is
    /// the pulse rate, not the transition rate.
    #[test]
    fn a_tape_leader_reads_as_500_hz() {
        let g = crate::Geometry::BAUD_500;
        let mut levels = Vec::new();
        let mut t = 0u64;
        for _ in 0..300 {
            levels.push((t, 1u8));
            levels.push((t + g.pulse_width / 2, 2));
            levels.push((t + g.pulse_width, 0));
            t += g.cell_zero;
        }
        let segs = segment(&levels, 8);
        assert_eq!(segs.len(), 1, "{segs:?}");
        assert!(
            segs[0].hz.abs_diff(497) < 10,
            "a leader should read near 500 Hz, got {}",
            segs[0].hz
        );
    }

    #[test]
    fn silence_describes_itself() {
        assert_eq!(describe(&[]), "audio silent");
        assert!(segment(&[], 8).is_empty());
        assert!(segment(&[(0, 1), (10, 0)], 8).is_empty());
    }

    #[test]
    fn the_description_is_compact() {
        let levels = square(440, 200, 0, 2, 0);
        let text = describe(&segment(&levels, 8));
        assert!(text.starts_with("audio 1 segment,"), "{text}");
        assert!(text.contains("tone"));
        // Cheap to read: a couple of short lines, not a waveform.
        assert!(text.len() < 120, "{} chars", text.len());
    }

    #[test]
    fn a_busy_passage_is_capped() {
        let mut levels = Vec::new();
        let mut t = 0u64;
        for i in 0..30 {
            let hz = 200 + i * 100;
            levels.extend(square(hz, 40, t, 2, 0));
            t = levels.last().unwrap().0 + 60_000;
        }
        let segs = segment(&levels, 6);
        assert_eq!(segs.len(), 6, "capped rather than unbounded");
    }

    /// The cap used to be a `truncate`, which passes the length assertion above while
    /// silently dropping every note past the sixth — and `describe` sums what it is
    /// given, so the caller was told a total roughly a quarter of the truth. The
    /// agent surface calls this with a limit of 8, so any tune busier than that was
    /// misreported.
    #[test]
    fn a_capped_summary_still_accounts_for_the_whole_passage() {
        let mut levels = Vec::new();
        let mut t = 0u64;
        for i in 0..30 {
            levels.extend(square(200 + i * 100, 40, t, 2, 0));
            t = levels.last().unwrap().0 + 60_000;
        }

        let full = segment(&levels, 64);
        let capped = segment(&levels, 6);
        assert!(
            full.len() > 6,
            "fixture must exceed the cap: {}",
            full.len()
        );
        assert_eq!(capped.len(), 6);

        let end = |v: &[Segment]| v.last().map(|s| s.start_us + s.dur_us).unwrap_or(0);
        assert_eq!(end(&capped), end(&full), "the summary must reach the end");
        assert_eq!(capped[0], full[0], "notes below the cap stay exact");

        // The folded row is the only one that is not a measured note, and it says so.
        assert_eq!(capped[5].kind, Kind::Noise);
        assert!(capped[..5].iter().all(|s| s.kind == Kind::Tone));

        assert!(
            describe(&capped).contains("segment"),
            "{}",
            describe(&capped)
        );
    }
}
