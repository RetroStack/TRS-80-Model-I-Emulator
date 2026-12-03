//! The `.CAS` container: the tape's bit stream, packed into bytes.
//!
//! No header and no magic number — a `.CAS` file begins directly with the leader, and
//! is identified by its content rather than a signature.
//!
//! # Alignment
//!
//! Written byte-aligned, read **alignment-agnostic**. Both conventions exist in the
//! wild, and both load on real hardware, because the ROM's sync search at `0296h`
//! shifts one bit at a time; a file whose leader is not a whole number of bytes is
//! perfectly loadable. Reading through [`crate::pulse::decode_bytes`] re-aligns on
//! the sync byte and so accepts either.

use crate::pulse::{decode_bytes, Bits, Geometry, Pulses, Report};
use alloc::vec::Vec;

/// The pause a Level II `CSAVE` leaves after the sync byte, in T-states beyond the cell.
///
/// `CSAVE` writes the leader and the sync byte, then works out its file name, then writes
/// `D3 D3 D3` (`2BF5`: `CALL 0284` comes before `CALL 2337`), so every tape it makes has
/// this stretch of silence there. Measured from the ROM's own output, the same on every
/// Level II build. A `.CAS` file keeps the bytes and not the timing, so a tape played from
/// one has to put it back.
///
/// Level II v1.0 to v1.2 need it. They look for the sync byte before working out CLOAD's
/// argument and clearing the program, the reverse of v1.3, and on a tape without the pause
/// the first `D3` has gone by before they are ready for it: CLOAD read on through the
/// whole tape looking for a header it had missed.
pub const SYNC_PAUSE: u64 = 2_037;

/// Turn a `.CAS` file into a playable tape.
///
/// `lead_in` is silence before the first pulse; a real deck needs a moment to come up
/// to speed, and starting a tape exactly on its first pulse is the one arrangement a
/// real machine never sees. After the sync byte comes [`SYNC_PAUSE`], as on a tape the
/// machine wrote.
pub fn cas_to_pulses(bytes: &[u8], g: Geometry, lead_in: u64) -> Pulses {
    let bits = Bits::from_bytes(bytes);
    match bits.find_sync(0) {
        Some(after) => bits.to_pulses_pausing(&g, lead_in, after, SYNC_PAUSE),
        None => bits.to_pulses(&g, lead_in),
    }
}

/// Recover a `.CAS` file from a tape.
pub fn pulses_to_cas(p: &Pulses, hint: Geometry) -> (Vec<u8>, Report) {
    decode_bytes(p, hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{file, LEADER_LEN};

    #[test]
    fn a_cas_file_round_trips() {
        let cas = file::basic_tape(b'A', &[0x00, 0x1A, 0x2B, 0x00, 0x00, 0x00]);
        let p = cas_to_pulses(&cas, Geometry::BAUD_500, 100_000);
        let (back, report) = pulses_to_cas(&p, Geometry::BAUD_500);
        // The decode starts at the sync byte, so compare from there.
        assert_eq!(&back[..], &cas[LEADER_LEN..]);
        assert!(report.dropouts.is_empty());
        assert!(report.baud.abs_diff(500) < 20);
    }

    /// The tape has the silence after the sync byte that `CSAVE` leaves, and nowhere else.
    #[test]
    fn a_cas_file_pauses_after_the_sync_byte_as_csave_does() {
        let cas = file::basic_tape(b'A', &[0x00, 0x1A, 0x2B, 0x00, 0x00, 0x00]);
        let g = Geometry::BAUD_500;
        let p = cas_to_pulses(&cas, g, 0);
        // The leader is a clock pulse a cell; the sync byte, A5, adds four data pulses and
        // ends on a one.
        let sync_end = LEADER_LEN * 8 + 12;
        let gap = p.instants[sync_end] - p.instants[sync_end - 1];
        assert_eq!(gap, g.cell_one - g.data_offset + SYNC_PAUSE);
        // Every other gap is a cell's.
        let longest_elsewhere = p
            .instants
            .windows(2)
            .enumerate()
            .filter(|&(i, _)| i != sync_end - 1)
            .map(|(_, w)| w[1] - w[0])
            .max()
            .unwrap();
        assert!(longest_elsewhere <= g.cell_zero, "{longest_elsewhere}");
    }

    #[test]
    fn a_file_whose_leader_is_short_still_loads() {
        // Tools in the wild truncate leaders; the sync byte is what matters.
        let mut cas = alloc::vec![0x00; 12];
        cas.extend_from_slice(&[0xA5, 0xD3, 0xD3, 0xD3, b'Z', 0x11, 0x22]);
        let p = cas_to_pulses(&cas, Geometry::BAUD_500, 0);
        let (back, _) = pulses_to_cas(&p, Geometry::BAUD_500);
        assert_eq!(back, &[0xA5, 0xD3, 0xD3, 0xD3, b'Z', 0x11, 0x22]);
    }
}
