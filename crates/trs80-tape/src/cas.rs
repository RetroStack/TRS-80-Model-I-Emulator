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

use crate::pulse::{decode_bytes, encode_bytes, Geometry, Pulses, Report};
use alloc::vec::Vec;

/// Turn a `.CAS` file into a playable tape.
///
/// `lead_in` is silence before the first pulse; a real deck needs a moment to come up
/// to speed, and starting a tape exactly on its first pulse is the one arrangement a
/// real machine never sees.
pub fn cas_to_pulses(bytes: &[u8], g: Geometry, lead_in: u64) -> Pulses {
    encode_bytes(bytes, &g, lead_in)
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
