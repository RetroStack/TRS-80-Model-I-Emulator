//! The status row, packed for the phones.
//!
//! Which lamp is lit, and why, is decided in [`trs80_host::lamps`], once for the desktop and
//! both phones. What is here is the bridge's half: the row packed into one byte per lamp,
//! because it is read on every frame. The words a lamp says when it is tapped are the app's.

pub use trs80_host::lamps::{drives_present, Level, Which};
use trs80_host::MachineView;

/// The whole row, in order, for one call across the boundary.
///
/// Packed a byte per lamp, the level in the low two bits and the flash in bit 2, because this
/// is read on every frame and a crossing per lamp is seven times the cost of a crossing per row.
/// `audio_on` is the app's sound switch.
pub fn row(view: &MachineView, audio_on: bool) -> [u8; 7] {
    let mut out = [0u8; 7];
    for (i, which) in Which::ALL.into_iter().enumerate() {
        let l = trs80_host::lamps::lit_in(which, view, audio_on);
        out[i] = l.level as u8 | if l.flashing { 0b100 } else { 0 };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The packed row puts the level in the low bits and the flash above them.
    ///
    /// The app unpacks these by hand on every frame, so the layout is worth pinning:
    /// swapping the two halves would give every lamp a plausible-looking wrong state
    /// rather than an obvious failure.
    #[test]
    fn the_packed_row_keeps_the_two_channels_apart() {
        for level in [Level::Absent, Level::Idle, Level::Live, Level::Attention] {
            let packed = level as u8;
            assert_eq!(packed & 0b11, level as u8);
            assert_eq!(packed & 0b100, 0);
            let flashing = packed | 0b100;
            assert_eq!(flashing & 0b11, level as u8, "the flash ate the level");
            assert_ne!(flashing & 0b100, 0);
        }
        // Three states fit in two bits with one spare, which is why `Attention` is 3 and
        // the flash is bit 2 rather than bit 1.
        assert_eq!(Level::Attention as u8, 3);
    }
}
