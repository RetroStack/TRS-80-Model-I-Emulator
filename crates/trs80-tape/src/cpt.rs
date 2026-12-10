//! The `.CPT` container — "cassette pulse train", from Tim Mann's xtrs.
//!
//! Where `.CAS` stores decoded bits, this stores the DAC codes and their timing to
//! the microsecond, so it can represent anything the machine can emit — including a
//! game using the cassette port as a speaker, which `.CAS` cannot express at all.
//!
//! # Encoding
//!
//! No header, no magic. Each record is two bytes little-endian:
//!
//! ```text
//! code = value | (delta_microseconds << 2)      // 2-bit value, 14-bit delta
//! ```
//!
//! `delta` is the time to wait *before* changing the output to `value`. When it will
//! not fit in 14 bits, the record is `FFFF` followed by one byte of value and four
//! bytes of delta, little-endian.

use crate::pulse::{Geometry, Pulses};
use crate::{TapeError, CPU_HZ};
use alloc::vec::Vec;

/// The escape marker for a delta too large for the packed form.
const ESCAPE: u16 = 0xFFFF;
/// Largest delta the packed form can hold.
const MAX_PACKED: u32 = 0x3FFF;

/// A DAC change: wait `delta_us`, then output `value`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Step {
    pub delta_us: u32,
    pub value: u8,
}

/// Parse a `.CPT` file into its steps.
///
/// A file that stops in the middle of an escaped record is an error, not a shorter tape:
/// nothing downstream can tell the difference, and the disk containers already settled
/// this question the other way.
pub fn parse(bytes: &[u8]) -> Result<Vec<Step>, TapeError> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 <= bytes.len() {
        let code = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        i += 2;
        if code == ESCAPE {
            // The record's start, the escape code, as the stray-byte case below gives: this
            // gave the byte after the escape.
            if i + 5 > bytes.len() {
                return Err(TapeError::Truncated { at: i - 2 });
            }
            let value = bytes[i] & 3;
            let delta_us =
                u32::from_le_bytes([bytes[i + 1], bytes[i + 2], bytes[i + 3], bytes[i + 4]]);
            i += 5;
            out.push(Step { delta_us, value });
        } else {
            out.push(Step {
                delta_us: (code >> 2) as u32,
                value: (code & 3) as u8,
            });
        }
    }
    // A stray final byte is the two-byte code cut in half, and the loop above simply
    // stops before it. Nothing at all is an empty tape; one byte is a damaged one.
    if i < bytes.len() {
        return Err(TapeError::Truncated { at: i });
    }
    Ok(out)
}

/// Serialise steps back to `.CPT` bytes.
pub fn write(steps: &[Step]) -> Vec<u8> {
    let mut out = Vec::with_capacity(steps.len() * 2);
    for s in steps {
        let v = (s.value & 3) as u16;
        if s.delta_us <= MAX_PACKED {
            out.extend_from_slice(&((s.delta_us as u16) << 2 | v).to_le_bytes());
        } else {
            out.extend_from_slice(&ESCAPE.to_le_bytes());
            out.push(s.value & 3);
            out.extend_from_slice(&s.delta_us.to_le_bytes());
        }
    }
    out
}

/// Turn a `.CPT` file into a playable tape.
///
/// The DAC codes are rendered back into the same pulse-instant convention every other
/// source uses — the `1 -> 2` transition, the large negative-going edge that
/// dominates on tape — so there is one detector rather than one per container.
pub fn cpt_to_pulses(bytes: &[u8], lead_in: u64) -> Result<Pulses, TapeError> {
    let mut instants = Vec::new();
    let mut t_us: u64 = 0;
    let mut prev = 0u8;
    for s in parse(bytes)? {
        // Checked: a few thousand of the longest records run the timeline past a `u64` of
        // T-states, which panicked a debug build and ran instants backwards in a release one.
        t_us = t_us
            .checked_add(u64::from(s.delta_us))
            .ok_or(TapeError::Overflow)?;
        if prev == 1 && s.value == 2 {
            let at = t_us
                .checked_mul(CPU_HZ)
                .map(|t| t / 1_000_000)
                .and_then(|t| t.checked_add(lead_in))
                .ok_or(TapeError::Overflow)?;
            instants.push(at);
        }
        prev = s.value;
    }
    Ok(Pulses::new(instants))
}

/// Render a tape as `.CPT`, reconstructing the ROM's `1 -> 2 -> 0` pulse shape around
/// each instant.
pub fn pulses_to_cpt(p: &Pulses, g: Geometry) -> Vec<u8> {
    // Half the excursion sits either side of the recorded instant: level 1 is entered
    // `half` before it, level 2 at it, rest `half` after.
    let half_us = (g.pulse_width / 2) * 1_000_000 / CPU_HZ;
    let mut steps = Vec::with_capacity(p.len() * 3);
    let mut cursor_us: u64 = 0;
    for &instant in &p.instants {
        let at_us = instant * 1_000_000 / CPU_HZ;
        let start = at_us.saturating_sub(half_us);
        // A gap longer than one record holds is written as several at rest, rather than cut
        // to 32 bits and the rest of the tape moved earlier.
        let mut gap = start.saturating_sub(cursor_us);
        while gap > u64::from(u32::MAX) {
            steps.push(Step {
                delta_us: u32::MAX,
                value: 0,
            });
            gap -= u64::from(u32::MAX);
        }
        steps.push(Step {
            delta_us: gap as u32,
            value: 1,
        });
        steps.push(Step {
            delta_us: half_us as u32,
            value: 2,
        });
        steps.push(Step {
            delta_us: half_us as u32,
            value: 0,
        });
        cursor_us = start + 2 * half_us;
    }
    write(&steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulse::encode_bytes;
    use alloc::vec;

    /// A file that stops in the middle of an escaped record is damaged, not shorter.
    ///
    /// It used to `break` and return the steps read so far, so a `.CPT` that lost its
    /// tail played back as a working tape that simply ended early — and nothing
    /// downstream could tell the two apart.
    #[test]
    fn a_cpt_that_stops_mid_record_is_refused() {
        // One ordinary step, then an escape whose five-byte body is cut short.
        let mut bytes = alloc::vec![0x08u8, 0x00];
        bytes.extend_from_slice(&ESCAPE.to_le_bytes());
        bytes.extend_from_slice(&[1, 0, 0]);
        // The escaped record's start, its escape code.
        let at = bytes.len() - 5;
        assert_eq!(parse(&bytes), Err(TapeError::Truncated { at }));
        assert!(cpt_to_pulses(&bytes, 0).is_err());

        // Complete the record and it reads.
        bytes.extend_from_slice(&[0, 0]);
        assert_eq!(parse(&bytes).unwrap().len(), 2);
    }

    #[test]
    fn the_packed_record_is_value_plus_delta_shifted_two() {
        let bytes = write(&[Step {
            delta_us: 1000,
            value: 2,
        }]);
        assert_eq!(bytes, vec![0xA2, 0x0F]); // (1000 << 2) | 2 = 0x0FA2, little-endian
        assert_eq!(parse(&bytes).unwrap()[0].delta_us, 1000);
        assert_eq!(parse(&bytes).unwrap()[0].value, 2);
    }

    #[test]
    fn a_long_gap_uses_the_escape_form() {
        // A motor stop leaves a gap of seconds, far past the 16383 us the packed
        // form can hold.
        let steps = [
            Step {
                delta_us: 1_000_000,
                value: 1,
            },
            Step {
                delta_us: 12,
                value: 0,
            },
        ];
        let bytes = write(&steps);
        assert_eq!(&bytes[..2], &[0xFF, 0xFF], "escape marker");
        assert_eq!(bytes.len(), 2 + 5 + 2);
        assert_eq!(parse(&bytes).unwrap(), steps);
    }

    /// Escape records of the longest delta, enough of them to run the timeline past what a
    /// `u64` of T-states can count, then one pulse.
    fn endless(records: usize) -> Vec<u8> {
        let mut steps = alloc::vec![
            Step {
                delta_us: u32::MAX,
                value: 0,
            };
            records
        ];
        steps.push(Step {
            delta_us: 1,
            value: 1,
        });
        steps.push(Step {
            delta_us: 1,
            value: 2,
        });
        write(&steps)
    }

    /// A `.cpt` whose timeline runs past what can be counted is refused. Summed unchecked,
    /// 3,000 of the longest records overflowed: a panic in a debug build, and in a release
    /// build instants that ran backwards.
    #[test]
    fn a_timeline_past_counting_is_refused() {
        assert_eq!(cpt_to_pulses(&endless(3_000), 0), Err(TapeError::Overflow));
        assert_eq!(cpt_to_pulses(&endless(10), 0).map(|p| p.len()), Ok(1));
    }

    /// A gap longer than one record can hold is written as several, not cut to 32 bits: a
    /// tape with a pulse 80 minutes in came back with it a few minutes in.
    #[test]
    fn a_gap_longer_than_a_record_survives() {
        let at = 80 * 60 * CPU_HZ;
        let cpt = pulses_to_cpt(&Pulses::new(alloc::vec![at]), Geometry::BAUD_500);
        let back = cpt_to_pulses(&cpt, 0).unwrap();
        assert_eq!(back.len(), 1);
        assert!(
            back.instants[0].abs_diff(at) < 4,
            "{} vs {at}",
            back.instants[0]
        );
    }

    #[test]
    fn a_tape_round_trips_through_cpt() {
        let g = Geometry::BAUD_500;
        let original = encode_bytes(&[0x00, 0xA5, 0xD3, 0x5A, 0xFF], &g, 50_000);
        let cpt = pulses_to_cpt(&original, g);
        let back = cpt_to_pulses(&cpt, 0).unwrap();
        assert_eq!(back.len(), original.len());
        // Microsecond quantisation costs at most a T-state or two per pulse, far
        // inside the ROM's tolerance; what matters is that the intervals survive.
        for (a, b) in original.instants.iter().zip(&back.instants) {
            assert!(a.abs_diff(*b) < 4, "{a} vs {b}");
        }
        // And the bits it carries must come back identical.
        let (bits, _) = crate::pulse::decode(&back, g);
        assert_eq!(bits.to_bytes(), [0x00, 0xA5, 0xD3, 0x5A, 0xFF]);
    }

    #[test]
    fn a_truncated_file_is_refused_rather_than_shortened() {
        // A stray final byte: the two-byte code is cut in half.
        assert_eq!(parse(&[0xFF]), Err(TapeError::Truncated { at: 0 }));
        // An escape whose five-byte body never arrives, at the escape code.
        assert_eq!(
            parse(&[0xFF, 0xFF, 0x01]),
            Err(TapeError::Truncated { at: 0 })
        );
        // Nothing at all is an empty tape, not a damaged one.
        assert_eq!(parse(&[]), Ok(vec![]));
    }
}
