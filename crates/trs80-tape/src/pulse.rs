//! Pulse timelines, and the bit codec that sits on top of them.
//!
//! # The encoding
//!
//! Each bit occupies a cell that opens with a **clock pulse**; a `1` adds a **data
//! pulse** at the cell midpoint, a `0` leaves that slot empty.
//!
//! ```text
//! 0:  |clock|.............|      one pulse, then silence to the end of the cell
//! 1:  |clock|....data.....|      pulse, half a cell, pulse
//! ```
//!
//! It is not FSK, and it is not 500/1000 Hz or 660/1320 Hz or 1200/2400 Hz tones.
//! Three documents in this project's research corpus say otherwise and all three are
//! wrong; the ROM writes a train of ~256 us bipolar spikes.
//!
//! The only pulse-to-pulse intervals a well-formed tape ever contains are therefore
//! about half a cell and about a whole cell, which is what makes the decoder below
//! robust: it is a single threshold, and the threshold has 100% margin either side.

use crate::{CPU_HZ, SYNC_BYTE};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Pulse geometry. Measured from the ROM, not derived.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Geometry {
    /// A `0` cell, start of clock pulse to start of the next.
    pub cell_zero: u64,
    /// A `1` cell. Thirteen T-states shorter than a `0` cell: the ROM's `LD B,87h`
    /// dead time is hand-tuned to match the two paths to within 0.37%.
    pub cell_one: u64,
    /// Clock pulse to data pulse within a `1` cell — 50.04% of the cell.
    pub data_offset: u64,
    /// Duration of the bipolar excursion itself: 227 T at level 1, then 227 at level
    /// 2, then back to rest.
    pub pulse_width: u64,
}

impl Geometry {
    /// Level II at 500 baud, exactly as `0264h` writes it.
    pub const BAUD_500: Geometry = Geometry {
        cell_zero: 3570,
        cell_one: 3557,
        data_offset: 1780,
        pulse_width: 454,
    };

    /// Level I, nominally 250 baud.
    ///
    /// Measured from the ROM, like `BAUD_500`. These used to be `BAUD_500` doubled —
    /// 7140/7114/3560 — under a comment saying that only the cell period changes and
    /// that there was no Level I ROM in this project to check it against. Both halves
    /// were wrong. Level I is slot 0 of the eight-option bundle, and letting it `CSAVE`
    /// gives a leader whose clock pulses are **6775** T apart, not 7140: the period is
    /// 1.898 times Level II's, not twice it.
    ///
    /// Note the relationship between the two cells inverts. On Level II a `1` cell is
    /// thirteen T shorter than a `0` cell; here it is fifty T **longer**. The data pulse
    /// still sits at almost exactly half the cell (3412 of 6825, 49.99%), which is the
    /// one thing that did carry over.
    ///
    /// The measured rate is therefore ~261 baud, not the nominal 250 the name and the
    /// `--baud 250` flag use. 250 is what the documentation calls it; 6775 T is what the
    /// ROM writes. `the_level_one_rom_writes_the_geometry_we_claim_it_does` in
    /// `trs80-core/tests/system_roms.rs` is the measurement, and it will fail if either
    /// ever stops being true.
    pub const BAUD_250: Geometry = Geometry {
        cell_zero: 6775,
        cell_one: 6825,
        data_offset: 3412,
        pulse_width: 454,
    };

    /// Nominal cell period, for threshold and estimate purposes.
    pub fn cell(&self) -> u64 {
        (self.cell_zero + self.cell_one) / 2
    }

    pub fn baud(&self) -> u32 {
        (CPU_HZ / self.cell()) as u32
    }

    /// Pick the geometry whose cell period best matches a measurement.
    pub fn nearest(cell: u64) -> Geometry {
        let a = Geometry::BAUD_500;
        let b = Geometry::BAUD_250;
        if cell.abs_diff(a.cell()) <= cell.abs_diff(b.cell()) {
            a
        } else {
            b
        }
    }
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry::BAUD_500
    }
}

/// A tape as pulse instants, in T-states from the start of the tape.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Pulses {
    pub instants: Vec<u64>,
}

impl Pulses {
    pub fn new(instants: Vec<u64>) -> Self {
        Pulses { instants }
    }

    pub fn len(&self) -> usize {
        self.instants.len()
    }

    pub fn is_empty(&self) -> bool {
        self.instants.is_empty()
    }

    pub fn end(&self) -> u64 {
        self.instants.last().copied().unwrap_or(0)
    }
}

/// A bit stream, most-significant bit first, as the tape carries it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Bits {
    pub bits: Vec<bool>,
}

impl Bits {
    pub fn new() -> Self {
        Bits::default()
    }

    pub fn len(&self) -> usize {
        self.bits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bits.is_empty()
    }

    pub fn push(&mut self, b: bool) {
        self.bits.push(b);
    }

    /// Unpack bytes MSB first. There are no start or stop bits at low speed.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut bits = Vec::with_capacity(bytes.len() * 8);
        for &b in bytes {
            for i in (0..8).rev() {
                bits.push(b >> i & 1 != 0);
            }
        }
        Bits { bits }
    }

    /// Pack from a bit offset, MSB first. A trailing partial byte is dropped.
    pub fn to_bytes_from(&self, offset: usize) -> Vec<u8> {
        let avail = self.bits.len().saturating_sub(offset);
        let mut out = Vec::with_capacity(avail / 8);
        let mut i = offset;
        while i + 8 <= self.bits.len() {
            let mut b = 0u8;
            for k in 0..8 {
                b = b << 1 | self.bits[i + k] as u8;
            }
            out.push(b);
            i += 8;
        }
        out
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_bytes_from(0)
    }

    /// Find the sync byte, **bit-aligned**, and return the bit index just past it.
    ///
    /// This mirrors the ROM at `0296h`, which shifts one bit at a time and compares
    /// the rolling low eight bits against `A5h`. Because of that, a tape's byte
    /// boundaries are advisory — motor spin-up routinely leaves the sync off a byte
    /// boundary on real hardware, and both byte-aligned and bit-aligned `.CAS` files
    /// exist in the wild for exactly this reason.
    pub fn find_sync(&self, from: usize) -> Option<usize> {
        self.find_byte(from, SYNC_BYTE)
    }

    /// Find any byte value at any bit offset; returns the bit index just past it.
    pub fn find_byte(&self, from: usize, needle: u8) -> Option<usize> {
        let mut acc: u8 = 0;
        let mut seen = 0usize;
        for (i, &b) in self.bits.iter().enumerate().skip(from) {
            acc = acc << 1 | b as u8;
            seen += 1;
            if seen >= 8 && acc == needle {
                return Some(i + 1);
            }
        }
        None
    }

    /// Encode as a pulse timeline starting at `start`.
    pub fn to_pulses(&self, g: &Geometry, start: u64) -> Pulses {
        let ones = self.bits.iter().filter(|&&b| b).count();
        let mut out = Vec::with_capacity(self.bits.len() + ones);
        let mut t = start;
        for &bit in &self.bits {
            out.push(t);
            if bit {
                out.push(t + g.data_offset);
                t += g.cell_one;
            } else {
                t += g.cell_zero;
            }
        }
        Pulses::new(out)
    }
}

/// What a decode saw, for diagnosing a tape that will not load.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Report {
    pub pulses: usize,
    pub bits: usize,
    /// Final cell-period estimate, in T-states.
    pub cell_cycles: u64,
    pub baud: u32,
    /// Gaps longer than three cells, as `(instant, length)`. On a real recording
    /// these are dropouts, and they are the usual reason a tape half-loads.
    pub dropouts: Vec<(u64, u64)>,
}

impl core::fmt::Display for Report {
    /// `tape info` prints this as its answer to "how healthy is the signal", and it was
    /// printing the `Debug` derive — field names, a duplicated pulse count, and
    /// `dropouts: []` where an empty state belongs.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{} bits at {} baud (cell {} T-states), ",
            self.bits, self.baud, self.cell_cycles
        )?;
        // Where, in seconds from the start of the tape, up to three places: a bare T-state
        // count said nothing, and two or more said only how many.
        let at = |instant: u64| format!("{:.2} s", instant as f64 / crate::CPU_HZ as f64);
        let shown: Vec<String> = self.dropouts.iter().take(3).map(|d| at(d.0)).collect();
        match (self.dropouts.len(), shown.as_slice()) {
            (0, _) => f.write_str("no dropouts"),
            (1, [one]) => write!(f, "1 dropout at {one}"),
            (n, [rest @ .., last]) if n <= 3 => {
                write!(f, "{n} dropouts at {} and {last}", rest.join(", "))
            }
            (n, shown) => write!(
                f,
                "{n} dropouts at {} and {} more",
                shown.join(", "),
                n - shown.len()
            ),
        }
    }
}

impl Report {
    #[cfg(test)]
    /// A dropout inside the payload is worth warning about specifically: three
    /// consecutive `00h` bytes terminate `CLOAD`, so a run of zeros inserted by a
    /// dropout truncates a program *silently and plausibly* — it lists fine, just
    /// short.
    pub fn suspicious(&self) -> bool {
        !self.dropouts.is_empty()
    }
}

/// Decode a pulse timeline into bits.
///
/// The cell period is tracked as it goes rather than assumed, so this handles 250 and
/// 500 baud without being told which, and survives the few percent of wow and flutter
/// a real deck contributes. `hint` seeds the estimate.
pub fn decode(p: &Pulses, hint: Geometry) -> (Bits, Report) {
    let mut bits = Bits::new();
    let mut report = Report {
        pulses: p.len(),
        ..Report::default()
    };
    let mut cell = bootstrap(&p.instants, hint);
    let pulses = &p.instants;
    let mut i = 0usize;

    while i < pulses.len() {
        let t = pulses[i];
        let Some(&next) = pulses.get(i + 1) else {
            // A trailing clock pulse with nothing after it can only be a 0.
            bits.push(false);
            break;
        };
        // Saturating, as each difference below: a timeline someone built that runs backwards
        // reads as no gap at all rather than panicking.
        let gap = next.saturating_sub(t);

        if gap * 10 < cell * 7 {
            // Closer to half a cell than to a whole one: this is a data pulse, so the
            // bit is a 1 and the pulse after it opens the next cell.
            bits.push(true);
            if let Some(&after) = pulses.get(i + 2) {
                // The second half of a 1 cell is the only interval the `i += 2` step
                // would otherwise skip past, so a dropout landing there has to be
                // checked here or it goes unreported.
                if after.saturating_sub(next) > cell * 3 {
                    if !leader_follows(pulses, i + 2, cell) {
                        report.dropouts.push((next, after.saturating_sub(next)));
                    }
                } else {
                    track(&mut cell, after.saturating_sub(t));
                }
            }
            i += 2;
        } else {
            bits.push(false);
            if gap > cell * 3 {
                if !leader_follows(pulses, i + 1, cell) {
                    report.dropouts.push((t, gap));
                }
            } else {
                track(&mut cell, gap);
            }
            i += 1;
        }
    }

    report.bits = bits.len();
    report.cell_cycles = cell;
    report.baud = (CPU_HZ / cell.max(1)) as u32;
    (bits, report)
}

/// How many whole cells in a row after a silence make it the gap before another file: 32 bytes
/// of a leader's zeros. A leader runs to 256; data with 32 zero bytes straight after a
/// dropout is not a thing a tape holds by chance.
const LEADER_CELLS: usize = 256;

/// Whether the pulses from `at` open with a leader, every interval a whole cell: what follows
/// the silence between two files, where a dropout resumes in the middle of the data. Without
/// this, the gap between the files of a multi-file tape was reported as a dropout.
fn leader_follows(pulses: &[u64], at: usize, cell: u64) -> bool {
    let Some(run) = pulses.get(at..at + LEADER_CELLS + 1) else {
        return false;
    };
    run.windows(2).all(|w| {
        let gap = w[1].saturating_sub(w[0]);
        gap * 10 >= cell * 7 && gap * 10 <= cell * 13
    })
}

/// Estimate the cell period from the tape itself, so the speed is discovered rather
/// than declared and a 250-baud tape loads without being announced as one.
///
/// A `0` spans a whole cell and a `1`'s clock-to-data spans half of one, so the upper
/// decile of the early intervals is a full cell. Taking a percentile rather than the
/// maximum ignores a stray dropout, and the window is early because every genuine
/// tape opens with a leader of `0` bits — which is also what resolves the format's
/// one real ambiguity, since a stream of nothing but `1`s is indistinguishable from
/// `0`s at twice the speed.
fn bootstrap(pulses: &[u64], hint: Geometry) -> u64 {
    if pulses.len() < 8 {
        return hint.cell();
    }
    let window = pulses.len().min(257);
    let mut gaps: Vec<u64> = pulses[..window].windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_unstable();
    gaps[gaps.len() * 9 / 10].max(1)
}

/// Fold a measured cell period into the running estimate, ignoring anything wild
/// enough to be a dropout or a splice rather than drift.
#[inline]
fn track(cell: &mut u64, measured: u64) {
    if measured * 10 > *cell * 6 && measured * 10 < *cell * 16 {
        *cell = (*cell * 3 + measured) / 4;
    }
}

/// Encode bytes as a pulse timeline, byte-aligned.
pub fn encode_bytes(bytes: &[u8], g: &Geometry, start: u64) -> Pulses {
    Bits::from_bytes(bytes).to_pulses(g, start)
}

/// Extract pulse instants from a stream of DAC level changes.
///
/// This is how the machine's own output becomes a tape, and it uses the same
/// convention as every other source: **the pulse instant is the `1 -> 2` transition**,
/// the large negative-going edge that physically dominates on tape. The choice is a
/// constant offset and the ROM cannot see it — but it must be the same on both sides
/// or nothing round-trips, so it lives here and nowhere else.
pub fn pulses_from_levels(levels: impl IntoIterator<Item = (u64, u8)>) -> Pulses {
    let mut instants = Vec::new();
    let mut prev = 0u8;
    for (cycle, level) in levels {
        if prev == 1 && level == 2 {
            instants.push(cycle);
        }
        prev = level;
    }
    Pulses::new(instants)
}

/// Decode a pulse timeline to bytes, finding byte alignment from the sync byte.
///
/// Returns the bytes **including** the sync, so the caller sees the same stream the
/// ROM does. If no sync is found the stream is taken as byte-aligned from the start,
/// which is what a hand-built or truncated file wants.
pub fn decode_bytes(p: &Pulses, hint: Geometry) -> (Vec<u8>, Report) {
    let (bits, report) = decode(p, hint);
    let start = match bits.find_sync(0) {
        // Back up over the sync byte itself so it appears in the output.
        Some(after) => after - 8,
        None => 0,
    };
    (bits.to_bytes_from(start), report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The report says where the tape drops out, in seconds, up to three places: it gave one
    /// dropout as a bare T-state count and two or more as a count alone.
    #[test]
    fn the_report_says_where_the_tape_drops_out() {
        use alloc::string::ToString;
        let report = |dropouts: Vec<(u64, u64)>| Report {
            pulses: 0,
            bits: 0,
            cell_cycles: 3548,
            baud: 500,
            dropouts,
        };
        let said = report(vec![(3_548_160, 10)]).to_string();
        assert!(said.ends_with("1 dropout at 2.00 s"), "{said}");
        let at = |s: u64| (s * crate::CPU_HZ, 10);
        let said = report(vec![at(1), at(2), at(3)]).to_string();
        assert!(
            said.ends_with("3 dropouts at 1.00 s, 2.00 s and 3.00 s"),
            "{said}"
        );
        let said = report(vec![at(1), at(2), at(3), at(4), at(5)]).to_string();
        assert!(
            said.ends_with("5 dropouts at 1.00 s, 2.00 s, 3.00 s and 2 more"),
            "{said}"
        );
    }
    use alloc::vec;

    /// Instants that run backwards decode to something rather than panic: the gap between
    /// them was taken unchecked. Every source in the crate makes them run forwards; a caller
    /// building a timeline by hand might not.
    /// The silence between two files on one tape, ended by the second file's leader, is not
    /// a dropout. It was reported as one, so every tape of more than one file looked damaged.
    #[test]
    fn the_gap_between_two_files_is_not_a_dropout() {
        let g = Geometry::BAUD_500;
        let mut file = vec![0u8; 64];
        file.extend_from_slice(&[0xA5, 0x55, 0x41, 0x42, 0x43]);
        let first = encode_bytes(&file, &g, 0);
        let after = first.instants.last().copied().unwrap() + 2 * CPU_HZ;
        let mut both = first.instants.clone();
        both.extend(encode_bytes(&file, &g, after).instants);
        let (_, report) = decode(&Pulses::new(both), g);
        assert!(!report.suspicious(), "{:?}", report.dropouts);

        // A gap in the middle of the data, with no leader after it, still is.
        let mut cut = first.instants.clone();
        let tail: Vec<u64> = cut.split_off(first.len() - 20);
        cut.extend(tail.iter().map(|t| t + CPU_HZ / 10));
        let (_, report) = decode(&Pulses::new(cut), g);
        assert!(report.suspicious());
    }

    #[test]
    fn instants_that_run_backwards_do_not_panic_the_decoder() {
        let _ = decode(
            &Pulses::new(vec![1_000, 500, 2_000, 1_500]),
            Geometry::BAUD_500,
        );
    }

    #[test]
    fn bits_round_trip_through_bytes() {
        let bytes = [0x00, 0xA5, 0xD3, 0xFF, 0x01, 0x80];
        let bits = Bits::from_bytes(&bytes);
        assert_eq!(bits.len(), 48);
        assert_eq!(bits.to_bytes(), bytes);
        // MSB first: A5 = 1010_0101.
        assert_eq!(
            &bits.bits[8..16],
            &[true, false, true, false, false, true, false, true]
        );
    }

    #[test]
    fn a_one_bit_gets_a_midpoint_pulse_and_a_zero_does_not() {
        let g = Geometry::BAUD_500;
        let p = Bits {
            bits: vec![false, true, false],
        }
        .to_pulses(&g, 0);
        assert_eq!(
            p.instants,
            vec![
                0,                           // cell 0 clock
                g.cell_zero,                 // cell 1 clock
                g.cell_zero + g.data_offset, // cell 1 data
                g.cell_zero + g.cell_one,    // cell 2 clock
            ]
        );
    }

    #[test]
    fn pulses_round_trip_to_bits_at_both_speeds() {
        for g in [Geometry::BAUD_500, Geometry::BAUD_250] {
            let bytes: Vec<u8> = (0..=255u8).collect();
            let p = encode_bytes(&bytes, &g, 12_345);
            let (bits, report) = decode(&p, g);
            assert_eq!(bits.to_bytes(), bytes, "at {} baud", g.baud());
            assert!(report.dropouts.is_empty());
            // The estimate should converge close to the real cell period.
            assert!(
                report.cell_cycles.abs_diff(g.cell()) < g.cell() / 50,
                "estimate {} vs {}",
                report.cell_cycles,
                g.cell()
            );
        }
    }

    /// The speed is discovered, not declared: a 250-baud tape decodes correctly even
    /// when the decoder is told to expect 500.
    #[test]
    fn the_decoder_finds_the_speed_on_its_own() {
        let bytes = [0x00, 0x00, 0xA5, 0xD3, 0x55, 0xAA, 0x0F];
        let p = encode_bytes(&bytes, &Geometry::BAUD_250, 0);
        let (bits, report) = decode(&p, Geometry::BAUD_500);
        assert_eq!(bits.to_bytes(), bytes);
        assert!(report.baud.abs_diff(250) < 20, "baud {}", report.baud);
    }

    /// Motor spin-up routinely leaves the sync byte off a byte boundary. The ROM
    /// copes because its search is bit-aligned, and so must we.
    #[test]
    fn sync_is_found_even_when_it_is_not_byte_aligned() {
        let mut bits = Bits {
            bits: vec![false, false, false], // three stray leader bits
        };
        for b in Bits::from_bytes(&[0x00, 0xA5, 0xD3, 0xD3, 0xD3, b'A', 0x42]).bits {
            bits.push(b);
        }
        let p = bits.to_pulses(&Geometry::BAUD_500, 0);
        let (bytes, _) = decode_bytes(&p, Geometry::BAUD_500);
        assert_eq!(bytes[0], 0xA5, "the stream re-aligns on the sync byte");
        assert_eq!(&bytes[1..5], &[0xD3, 0xD3, 0xD3, b'A']);
    }

    /// A dropout inside a `1` cell — between its data pulse and the next clock — is
    /// the case the decoder's two-pulse step would otherwise stride straight over.
    #[test]
    fn a_dropout_is_reported_rather_than_swallowed() {
        let g = Geometry::BAUD_500;
        // A leader first, so the cell period is unambiguous, then all-ones data.
        let mut p = encode_bytes(&[0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF], &g, 0);
        let split = p.instants.len() - 8;
        // Shift the tail far into the future: a 40 ms hole in the tape.
        for t in &mut p.instants[split..] {
            *t += 70_000;
        }
        let (_, report) = decode(&p, g);
        assert_eq!(report.dropouts.len(), 1, "{report:?}");
        assert!(report.suspicious());
    }

    #[test]
    fn wow_and_flutter_do_not_break_the_decode() {
        let g = Geometry::BAUD_500;
        let bytes = [0x00, 0xA5, 0x5A, 0xFF, 0x00, 0x3C, 0x81];
        // Started clear of zero: the warp below shifts the first instants
        // backwards by up to 600 cycles, and from a start of 0 that wraps
        // round through u64, leaving the timeline non-monotonic. It survived
        // in release, where the resulting nonsense gap was thrown out by
        // `bootstrap`'s percentile, and panicked in debug.
        let mut p = encode_bytes(&bytes, &g, 1_000);
        // A slow +-3% sinusoidal time warp, integer-only: a crude triangle is a
        // harsher test than a sine and needs no floating point.
        for (i, t) in p.instants.iter_mut().enumerate() {
            let phase = (i % 40) as i64 - 20; // -20..20
            *t = (*t as i64 + phase * 30) as u64;
        }
        let (bits, _) = decode(&p, g);
        assert_eq!(bits.to_bytes(), bytes);
    }
}
